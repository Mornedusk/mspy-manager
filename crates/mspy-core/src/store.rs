use crate::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, TryLockError},
    io::{BufReader, Read, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

// Keep the lock file in place. Closing the handle releases the lease even
// after a crash, and every session continues to lock the same file.
#[derive(Debug)]
pub(crate) struct ProfileLock {
    _file: File,
}

impl ProfileLock {
    pub(crate) fn acquire(root: &Path) -> Result<Self> {
        dir(root)?;
        let path = root.join(".mspy-profile.lock");
        let mut options = File::options();
        options.write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0x01 | 0x02); // Share reads and writes, deny deletion.
        }
        let file = options.open(&path)?;
        regular(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(Error::new(
                ErrorKind::Busy,
                "其他会话正在使用此配置，请稍后重试",
            )),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

pub(crate) fn millis() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| d.as_millis().try_into().ok())
        .ok_or_else(|| invalid("系统时间无效"))
}
pub(crate) fn digest(b: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(b) {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}
pub(crate) fn bounded(path: &Path, max: u64) -> Result<Vec<u8>> {
    let f = File::open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() || meta.len() > max {
        return Err(invalid("文件过大或不是普通文件"));
    }
    let mut out = Vec::new();
    BufReader::new(f).take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(invalid("文件超过大小上限"));
    }
    Ok(out)
}

pub(crate) fn regular(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    let link = std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0;
    #[cfg(not(windows))]
    let link = meta.is_symlink();
    if link {
        return Err(Error::new(
            ErrorKind::Denied,
            "不允许使用重解析点或符号链接",
        ));
    }
    Ok(())
}
pub(crate) fn dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    regular(path)
}
pub(crate) fn external(root: &Path, path: &Path) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("文件名无效"))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let root = root.canonicalize()?;
    let lower = |p: &Path| p.to_string_lossy().to_lowercase().replace('\\', "/");
    let private = lower(&root);
    let dir = lower(&parent);
    let name = name.to_ascii_lowercase();
    if path.try_exists()? {
        regular(path)?
    }
    if dir == private
        || dir.starts_with(&(private + "/"))
        || dir.contains("/microsoft/inputmethod/chs/")
        || dir.ends_with("/microsoft/inputmethod/chs")
        || dir.ends_with("/inputmethod/chs")
        || name.starts_with("chspinyin")
        || name.starts_with("chsdoublepinyin")
        || name.contains(':')
        || name.ends_with([' ', '.'])
    {
        return Err(Error::new(
            ErrorKind::Denied,
            "不能覆盖内部存储或输入法文件",
        ));
    }
    Ok(())
}
// Only the manifest publishes the revision. A failed write can leave an
// unreferenced file, but its name will never be reused.
pub(crate) fn atomic_new(path: &Path, bytes: &[u8]) -> Result<bool> {
    let mut file = match File::create_new(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(true)
}

pub(crate) fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static NONCE: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_file_name(format!(
        ".mspy-{}-{}-{}.tmp",
        std::process::id(),
        millis()?,
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = File::create_new(&tmp)?;
    let result = (|| {
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
#[derive(Serialize, Deserialize)]
struct Document<T> {
    schema: u32,
    data: T,
}
pub(crate) fn serialize<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(&Document {
        schema: 1,
        data: value,
    })
    .map_err(|_| codec::bad())
}
pub(crate) fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let doc: Document<T> = serde_json::from_slice(bytes).map_err(|_| codec::bad())?;
    if doc.schema != 1 {
        return Err(unsupported("不支持的存储版本"));
    }
    Ok(doc.data)
}
pub(crate) fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    regular(path)?;
    parse(&bounded(path, 128 * 1024 * 1024)?)
}
pub(crate) fn load<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    if path.try_exists()? {
        read(path)
    } else {
        Ok(T::default())
    }
}
pub(crate) fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    atomic(path, &serialize(value)?)
}
