//! Observation only. The private IME refresh interface is not a broadcast
//! contract, and a dirty ChsIME process can save stale UDL data on exit.
use crate::{
    apply::verify,
    discovery::{filename, known_folder},
    instance::{current_sid, process_sid},
    native::{Kernel, win_error},
};
use mspy_core::{CommitReport, Image, Reload, Result};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::Path, thread, time::Duration};
use windows::{
    Win32::{
        Foundation::ERROR_NO_MORE_FILES,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::Shell::FOLDERID_System,
    },
    core::PWSTR,
};

#[derive(Clone, Copy)]
enum Status {
    Running,
    Absent,
    Unknown,
}

fn session(pid: u32) -> Result<u32> {
    let mut value = 0;
    // SAFETY: valid writable session ID out parameter.
    unsafe { ProcessIdToSessionId(pid, &mut value) }.map_err(win_error)?;
    Ok(value)
}
fn matches_process(pid: u32, own_session: u32, own_sid: &str, exe: &Path) -> Result<bool> {
    if session(pid)? != own_session {
        return Ok(false);
    }
    // SAFETY: query-only access. The snapshot's PID can go stale, so verify
    // the opened process image and token and recheck session while pinned.
    let process = Kernel(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(win_error)?,
    );
    let mut name = vec![0u16; 32768];
    let mut len = name.len() as u32;
    // SAFETY: the mutable array spans len UTF-16 units. On success len
    // excludes the NUL and the process handle stays live through the call.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(name.as_mut_ptr()),
            &mut len,
        )
    }
    .map_err(win_error)?;
    let name = OsString::from_wide(&name[..len as usize]);
    Ok(name.eq_ignore_ascii_case(exe.as_os_str())
        && process_sid(process.0)? == own_sid
        && session(pid)? == own_session)
}

fn inspect() -> Result<Status> {
    let own_session = session(std::process::id())?;
    let own_sid = current_sid()?;
    let exe = known_folder(&FOLDERID_System)?.join(r"InputMethod\CHS\ChsIME.exe");
    // SAFETY: snapshot has a single owner. Toolhelp requires dwSize and
    // writes only within this initialized PROCESSENTRY32W on each call.
    let snapshot =
        Kernel(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(win_error)?);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut next = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    let mut status = Status::Absent;
    while next.is_ok() {
        let end = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if OsString::from_wide(&entry.szExeFile[..end]).eq_ignore_ascii_case("ChsIME.exe") {
            match matches_process(entry.th32ProcessID, own_session, &own_sid, &exe) {
                Ok(true) => return Ok(Status::Running),
                Err(_) => status = Status::Unknown,
                Ok(false) => {}
            }
        }
        // SAFETY: same valid snapshot and sized out buffer as Process32FirstW.
        next = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    if let Err(e) = next
        && e.code() != ERROR_NO_MORE_FILES.to_hresult()
    {
        return Err(win_error(e));
    }
    Ok(status)
}

pub(super) fn notify(dir: &Path, changes: &Image) -> CommitReport {
    // WM_SETTINGCHANGE has no supported dictionary reload contract. Avoid
    // waiting on unrelated desktop windows and verify the files directly.
    let status = inspect().unwrap_or(Status::Unknown);
    if !matches!(status, Status::Absent) {
        thread::sleep(Duration::from_millis(80));
    }
    report(dir, changes, status)
}

fn report(dir: &Path, changes: &Image, status: Status) -> CommitReport {
    let mut note = String::from(match status {
        Status::Running => "词库已保存。微软拼音正在运行，切换输入法后请确认候选词是否生效。",
        Status::Absent => "词库已保存。当前会话未发现微软拼音进程，请在下次启用微软拼音时确认。",
        Status::Unknown => "词库已保存。无法确认微软拼音进程状态，请重新启用输入法并确认。",
    });
    for (&slot, bytes) in changes {
        if let Err(e) = verify(&dir.join(filename(slot)), bytes) {
            note = if e.kind == mspy_core::ErrorKind::Changed {
                "保存后检测到词库被再次改写，可能是输入法缓存写回。请重新加载并核对快照。".into()
            } else {
                "保存后无法复核词库内容，请重新加载并检查快照。".into()
            };
            break;
        }
    }
    CommitReport {
        reload: Reload::Pending,
        warning: Some(note),
    }
}

#[test]
fn late_write_and_readback_are_never_activation_signals() {
    use mspy_core::Slot;
    use std::fs;
    let dir = std::env::temp_dir().join(format!(
        "mspy-reload-{:?}",
        windows::core::GUID::new().unwrap()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join(filename(Slot::Udl));
    let expected = Image::from([(Slot::Udl, Some(b"saved".as_slice().into()))]);
    fs::write(&path, b"saved").unwrap();
    let waiting = report(&dir, &expected, Status::Absent);
    fs::write(&path, b"late overwrite").unwrap();
    let overwritten = report(&dir, &expected, Status::Running);
    fs::remove_file(&path).unwrap();
    fs::remove_dir(&dir).unwrap();
    assert_eq!(waiting.reload, Reload::Pending);
    assert_eq!(overwritten.reload, Reload::Pending);
    assert!(overwritten.warning.unwrap().contains("再次改写"));
}
