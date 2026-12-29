//! Fixed-name, same-volume publication. Core owns the durable pre-commit
//! snapshot/journal. These short-lived siblings are for immediate compensation.
use crate::{
    discovery::{SLOTS, filename, known_folder},
    instance::scope,
    native::{Kernel, last_error, win_error},
    reload,
};
use mspy_core::{Bytes, CommitReport, Error, ErrorKind, Image, LiveIme, Reload, Result, Slot};
#[cfg(test)]
mod tests;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{FILETIME, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Storage::FileSystem::*,
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        UI::Shell::FOLDERID_RoamingAppData,
    },
    core::{GUID, HSTRING},
};

pub(crate) struct WindowsLiveIme {
    dir: PathBuf,
    live: bool,
    #[cfg(test)]
    after_publish: Option<fn(&Path)>,
}
const _: fn() = || {
    fn check<T: Send + 'static>() {}
    check::<WindowsLiveIme>()
};

fn changed() -> Error {
    Error::new(ErrorKind::Changed, "词库已在外部更改，请重新加载后重试。")
}
fn unsafe_path() -> Error {
    Error::new(
        ErrorKind::Denied,
        "词库路径包含重解析点或文件类型异常，已停止操作。",
    )
}
fn io_error(e: io::Error) -> Error {
    let mut err = Error::from(e);
    if matches!(err.os_code, Some(32 | 33)) {
        err.kind = ErrorKind::Busy;
    }
    err
}

struct WriteLock(Kernel);
impl WriteLock {
    fn acquire(name: &str) -> Result<Self> {
        let name = HSTRING::from(name);
        // SAFETY: default security, non-inheritable, valid NUL-terminated name.
        // The calling thread keeps and releases any acquired ownership.
        let mutex = Kernel(unsafe { CreateMutexW(None, false, &name) }.map_err(win_error)?);
        match unsafe { WaitForSingleObject(mutex.0, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(mutex)),
            WAIT_TIMEOUT => Err(Error::new(ErrorKind::Busy, "另一个实例正在写入词库。")),
            _ => Err(last_error()),
        }
    }
}
impl Drop for WriteLock {
    fn drop(&mut self) {
        // SAFETY: WriteLock is thread-local and always owns one acquisition.
        unsafe {
            let _ = ReleaseMutex(self.0.0);
        }
    }
}

impl WindowsLiveIme {
    pub(super) fn profile(dir: PathBuf) -> Self {
        Self {
            dir,
            live: true,
            #[cfg(test)]
            after_publish: None,
        }
    }
    #[cfg(test)]
    pub(crate) fn from_dir(dir: PathBuf) -> Self {
        Self {
            dir,
            live: false,
            after_publish: None,
        }
    }

    // Hold directory handles without FILE_SHARE_DELETE to prevent a switch
    // of the profile subtree while staging, replacing or compensating.
    fn pin(&self) -> Result<Vec<File>> {
        let mut dirs = Vec::new();
        if self.live {
            let root = known_folder(&FOLDERID_RoamingAppData)?;
            let microsoft = root.join("Microsoft");
            let input = microsoft.join("InputMethod");
            if input.join("Chs") != self.dir {
                return Err(unsafe_path());
            }
            dirs.extend([root, microsoft, input]);
        }
        dirs.push(self.dir.clone());
        dirs.iter()
            .map(|dir| {
                let f = OpenOptions::new()
                    .access_mode((FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY).0)
                    .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
                    .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
                    .open(dir)
                    .map_err(io_error)?;
                let m = f.metadata()?;
                if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                    return Err(unsafe_path());
                }
                Ok(f)
            })
            .collect()
    }
    pub(super) fn check_profile(&self) -> Result<()> {
        let _pins = self.pin()?;
        for slot in SLOTS {
            validate_entry(&self.dir.join(filename(slot)))?;
        }
        Ok(())
    }
}

fn validate_entry(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if !m.is_file() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 => {
            Err(unsafe_path())
        }
        Ok(_) => Ok(true),
        Err(e) if e.raw_os_error() == Some(2) => Ok(false), // ERROR_FILE_NOT_FOUND only
        Err(e) => Err(io_error(e)),
    }
}

struct Version {
    bytes: Option<Bytes>,
    time: u64,
}

fn read_file(path: &Path) -> Result<Version> {
    // Don't follow a symlink inserted since discovery. Deny writes for the
    // short read, so a sharing conflict cannot masquerade as a valid image.
    let file = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(2) => {
            return Ok(Version {
                bytes: None,
                time: 0,
            });
        }
        Err(e) => return Err(io_error(e)),
    };
    read_open(&file)
}

const MAX_SLOT_BYTES: u64 = 32 * 1024 * 1024;

fn read_open(file: &File) -> Result<Version> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(unsafe_path());
    }
    let oversized = || Error::new(ErrorKind::BadFormat, "词库文件超过 32 MiB，已停止读取。");
    if meta.len() > MAX_SLOT_BYTES {
        return Err(oversized());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_SLOT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > MAX_SLOT_BYTES {
        return Err(oversized());
    }
    if meta.len() != bytes.len() as u64 {
        return Err(changed());
    }
    Ok(Version {
        bytes: Some(bytes.into()),
        time: meta.last_write_time(),
    })
}

pub(super) fn verify(path: &Path, expected: &Option<Bytes>) -> Result<u64> {
    let actual = read_file(path)?;
    if actual.bytes != *expected {
        return Err(changed());
    }
    Ok(actual.time)
}

impl LiveIme for WindowsLiveIme {
    fn read(&mut self) -> Result<Image> {
        let _pins = self.pin()?;
        SLOTS
            .into_iter()
            .map(|s| Ok((s, read_file(&self.dir.join(filename(s)))?.bytes)))
            .collect()
    }

    fn commit(&mut self, expected: &Image, changes: &Image) -> Result<CommitReport> {
        let _pins = self.pin()?;
        let _locks;
        let _fixture_lock;
        if self.live {
            let sid = scope()?;
            // Local protects this session. The second mutex also covers a
            // concurrent RDP session using the same roaming profile.
            _locks = [
                WriteLock::acquire(&format!(r"Local\MSPY.Manager.Write.{sid}"))?,
                WriteLock::acquire(&format!(r"Global\MSPY.Manager.Write.{sid}"))?,
            ];
        } else {
            _fixture_lock = OpenOptions::new()
                .write(true)
                .create_new(true)
                .share_mode(0)
                .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
                .open(self.dir.join(".mspy-test.lock"))
                .map_err(io_error)?;
        }
        for slot in SLOTS {
            validate_entry(&self.dir.join(filename(slot)))?;
        }
        let mut plan = Vec::new();
        for (&slot, after) in changes {
            let path = self.dir.join(filename(slot));
            let before = expected.get(&slot).ok_or_else(changed)?;
            let time = verify(&path, before)?;
            if before != after {
                let edit = Edit::new(slot, path, before, after, time)?;
                edit.check_native_state()?;
                plan.push(edit);
            }
        }
        let mut attempted = 0;
        let result: Result<()> = (|| {
            for edit in &mut plan {
                attempted += 1;
                edit.publish()?;
                #[cfg(test)]
                if let Some(inject) = self.after_publish.take() {
                    inject(&edit.path);
                }
            }
            // Recheck the whole set while all reversible backups still exist.
            for edit in &plan {
                edit.check_output()?;
            }
            Ok(())
        })();
        if let Err(mut cause) = result {
            let mut recovered = true;
            for edit in plan[..attempted].iter().rev() {
                if edit.compensate().is_err() {
                    recovered = false;
                }
            }
            if !recovered {
                cause.kind = ErrorKind::RecoveryRequired;
                cause.message =
                    "部分词库未能安全还原。已保留恢复副本，请检查快照和外部更改。".into();
            }
            return Err(cause);
        }
        let mut cleanup_failed = false;
        for edit in &plan {
            if edit.before.is_some() && remove_verified(&edit.backup, edit.before).is_err() {
                cleanup_failed = true;
            }
        }
        let mut report = if self.live && !plan.is_empty() {
            reload::notify(&self.dir, changes)
        } else {
            CommitReport {
                reload: Reload::Unavailable,
                warning: None,
            }
        };
        if cleanup_failed {
            report
                .warning
                .get_or_insert_default()
                .push_str("未能清理临时恢复副本，请检查词库目录。");
        }
        Ok(report)
    }
}

fn sibling(path: &Path) -> Result<PathBuf> {
    let id = GUID::new().map_err(win_error)?;
    Ok(path.with_file_name(format!(".mspy-{id:?}.tmp")))
}
fn move_new(from: &Path, to: &Path) -> Result<()> {
    // SAFETY: paths are NUL-terminated sibling names. Without REPLACE_EXISTING
    // this fails rather than overwriting a file that appeared after our read.
    unsafe {
        MoveFileExW(
            &HSTRING::from(from),
            &HSTRING::from(to),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(win_error)
}
fn replace(path: &Path, source: &Path, backup: &Path) -> Result<()> {
    if validate_entry(backup)? {
        return Err(changed());
    }
    // SAFETY: three distinct same-directory names with live UTF-16 buffers.
    // Normal ACL merge, no unsupported REPLACEFILE_WRITE_THROUGH flag.
    unsafe {
        ReplaceFileW(
            &HSTRING::from(path),
            &HSTRING::from(source),
            &HSTRING::from(backup),
            Default::default(),
            None,
            None,
        )
    }
    .map_err(win_error)
}
fn remove_verified(path: &Path, expected: &Option<Bytes>) -> Result<()> {
    // Keep the same handle for comparison and disposition. Another writer
    // cannot replace the name or slip a write between verification and close.
    let file = OpenOptions::new()
        .access_mode((FILE_GENERIC_READ | DELETE).0)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(io_error)?;
    if read_open(&file)?.bytes != *expected {
        return Err(changed());
    }
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: file owns a handle with DELETE access. The disposition
    // structure is initialized, correctly sized, and borrowed synchronously.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            (&raw const info).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(win_error)
}

const TWO_SECONDS: u64 = 20_000_000; // FILETIME ticks
struct Stage {
    path: PathBuf,
    published: bool,
}
impl Drop for Stage {
    fn drop(&mut self) {
        // An unpublished file belongs to this operation only.
        if !self.published {
            let _ = fs::remove_file(&self.path);
        }
    }
}
impl Stage {
    fn create(dest: &Path, bytes: &Bytes, prev: u64) -> Result<Self> {
        let path = sibling(dest)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&path)
            .map_err(io_error)?;
        let stage = Self {
            path,
            published: false,
        };
        // Ensure the handle closes before the cleanup guard on error as well.
        let write = (|| -> Result<()> {
            file.write_all(bytes)?;
            file.sync_all()?;
            let min = prev.checked_add(TWO_SECONDS).ok_or_else(changed)?;
            let next = file.metadata()?.last_write_time().max(min);
            let when = FILETIME {
                dwLowDateTime: next as u32,
                dwHighDateTime: (next >> 32) as u32,
            };
            // SAFETY: live, exclusively owned writable file. Only last-write
            // time is set. Leave creation and access times to the filesystem.
            unsafe { SetFileTime(HANDLE(file.as_raw_handle()), None, None, Some(&when)) }
                .map_err(win_error)?;
            file.sync_all()?;
            Ok(())
        })();
        drop(file);
        write?;
        let staged = read_file(&stage.path)?;
        if staged.bytes.as_ref() != Some(bytes) || staged.time.saturating_sub(prev) < TWO_SECONDS {
            return Err(changed());
        }
        Ok(stage)
    }
}

struct Edit<'a> {
    slot: Slot,
    path: PathBuf,
    backup: PathBuf,
    before: &'a Option<Bytes>,
    after: &'a Option<Bytes>,
    previous: u64,
    attempted: bool,
    published: bool,
}
impl<'a> Edit<'a> {
    fn new(
        slot: Slot,
        path: PathBuf,
        before: &'a Option<Bytes>,
        after: &'a Option<Bytes>,
        previous: u64,
    ) -> Result<Self> {
        Ok(Self {
            slot,
            backup: sibling(&path)?,
            path,
            before,
            after,
            previous,
            attempted: false,
            published: false,
        })
    }
    fn check_native_state(&self) -> Result<()> {
        if self.slot != Slot::Udl {
            return Ok(());
        }
        if validate_entry(&self.path.with_file_name("ChsPinyinUDL_Setting.dat"))? {
            return Err(Error::new(
                ErrorKind::Busy,
                "检测到微软拼音有待合并的设置词库（ChsPinyinUDL_Setting.dat），请先等待输入法完成合并后重试。",
            ));
        }
        // The preimage is verified against the live UDL at both call sites.
        let backup = read_file(&self.path.with_file_name("ChsPinyinUDL.dat.bak"))?;
        if backup.bytes.is_some() && backup.bytes != *self.before {
            return Err(Error::new(
                ErrorKind::Changed,
                "检测到 ChsPinyinUDL.dat 与系统备份不一致，输入法可能正在写入，请稍后刷新重试。",
            ));
        }
        Ok(())
    }
    fn publish(&mut self) -> Result<()> {
        let mut stage = self
            .after
            .as_ref()
            .map(|bytes| Stage::create(&self.path, bytes, self.previous))
            .transpose()?;
        // A native import or save could start while staging this or an earlier slot.
        self.check_native_state()?;
        if verify(&self.path, self.before)? != self.previous {
            return Err(changed());
        }
        self.attempted = true;
        let result = match (&stage, self.before) {
            (Some(stage), Some(_)) => replace(&self.path, &stage.path, &self.backup),
            (Some(stage), None) => move_new(&stage.path, &self.path),
            (None, Some(_)) => move_new(&self.path, &self.backup),
            (None, None) => return Ok(()),
        };
        result.map_err(|e| {
            if matches!(e.os_code, Some(2 | 80 | 183)) {
                changed()
            } else {
                e
            }
        })?;
        self.published = true;
        if let Some(stage) = &mut stage {
            stage.published = true;
        }
        self.check_output()?;
        if self.before.is_some() {
            verify(&self.backup, self.before)?;
        }
        Ok(())
    }
    fn check_output(&self) -> Result<()> {
        let time = verify(&self.path, self.after)?;
        if self.after.is_some() && time.saturating_sub(self.previous) < TWO_SECONDS {
            return Err(changed());
        }
        Ok(())
    }
    fn compensate(&self) -> Result<()> {
        if !self.attempted {
            return Ok(());
        }
        let backup = read_file(&self.backup)?.bytes;
        // ReplaceFileW can move the original aside and still return failure.
        // Failed non-replacing moves cannot have published our bytes.
        if !self.published && backup.is_none() {
            if self.before.is_some() {
                verify(&self.path, self.before)?;
            }
            return Ok(());
        }
        let current = read_file(&self.path)?.bytes;
        if current == *self.before {
            if backup.is_some() {
                remove_verified(&self.backup, self.before)?;
            }
            return Ok(());
        }
        if backup != *self.before {
            return Err(changed());
        }
        if current.is_none() && backup.is_some() && (!self.published || self.after.is_none()) {
            move_new(&self.backup, &self.path)?;
        } else {
            if current != *self.after {
                return Err(changed());
            }
            // Capture the displaced output too. If another writer slipped
            // into the final compare/rename gap, preserve it for recovery.
            let displaced = sibling(&self.path)?;
            if backup.is_some() {
                replace(&self.path, &self.backup, &displaced)?;
            } else {
                move_new(&self.path, &displaced)?;
            }
            remove_verified(&displaced, self.after)?;
        }
        verify(&self.path, self.before)?;
        Ok(())
    }
}
