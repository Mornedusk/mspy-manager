//! Live IME refresh and post-commit readback verification.
//!
//! On Windows 11 TSF3 (`ctfmon.exe` -> `InputService.dll` -> `ChsAdvancedDS.dll`),
//! Microsoft Pinyin reloads `ChsPinyinEUDPv1.lex` into its mapped cache
//! `ChsPinyinEUDPv2.lex` inside `ChsAdvancedDS::SetCustomData` whenever TSF
//! focus enters an input control with a new `GetTickCount()` setting timestamp.
//!
//! Because `ChsAdvancedDS.dll` opens `ChsPinyinEUDPv2.lex` with
//! `FILE_FLAG_DELETE_ON_CLOSE` and then calls `DeleteFileW` after closing it in
//! `UDPEngine::ReloadEUDPFiles`, the first reload attempt unmaps/deletes `v2`
//! and aborts with `ERROR_FILE_NOT_FOUND` (`0x80070002`) before `CopyFileW`.
//! A second focus transition on a strictly newer `GetTickCount()` tick completes
//! `CopyFileW(v1, v2)` and remaps `v2` in ~20-40 ms.
use crate::{
    apply::verify,
    discovery::{filename, known_folder},
    instance::{current_sid, process_sid},
    native::{Kernel, win_error},
};
use mspy_core::{CommitReport, Image, Reload, Result, Slot};
use std::{
    ffi::OsString,
    fs,
    os::windows::{ffi::OsStringExt, fs::MetadataExt},
    path::Path,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, ERROR_NO_MORE_FILES, HWND, LPARAM, LRESULT, WPARAM},
        Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            LibraryLoader::GetModuleHandleW,
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{
            Input::KeyboardAndMouse::SetFocus,
            Shell::FOLDERID_System,
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                GetForegroundWindow, GetWindowThreadProcessId, LWA_ALPHA, MSG, PM_REMOVE,
                PeekMessageW, RegisterClassW, SW_SHOW, SetForegroundWindow,
                SetLayeredWindowAttributes, ShowWindow, TranslateMessage, WNDCLASSW, WS_CHILD,
                WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
            },
        },
    },
    core::{PCWSTR, PWSTR, w},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount() -> u32;
}

const EUDP_CACHE_FILE: &str = "ChsPinyinEUDPv2.lex";
const REFRESH_CLASS: PCWSTR = w!("MspyManagerImeRefreshHost");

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

fn file_mtime(path: &Path) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return None;
    }
    Some(meta.last_write_time())
}

fn own_foreground_window() -> Option<HWND> {
    // SAFETY: GetForegroundWindow and GetWindowThreadProcessId accept any HWND.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        (pid == std::process::id()).then_some(fg)
    }
}

unsafe extern "system" fn refresh_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: standard default message processing for a minimal tool window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn ensure_refresh_class() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        // SAFETY: static NUL-terminated class name and current module handle.
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else {
                return false;
            };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(refresh_wndproc),
                hInstance: module.into(),
                lpszClassName: REFRESH_CLASS,
                ..Default::default()
            };
            // Non-zero atom means newly registered; ERROR_CLASS_ALREADY_EXISTS
            // is also fine if another initialization path registered it.
            RegisterClassW(&wc) != 0
                || windows::Win32::Foundation::GetLastError().0
                    == windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS.0
        }
    })
}

fn pump_messages(duration: Duration) {
    let deadline = Instant::now() + duration;
    let mut msg = MSG::default();
    loop {
        // SAFETY: valid MSG buffer on the current thread's message queue.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn wait_for_next_tick() {
    // SAFETY: GetTickCount is a pure kernel32 query with no side effects.
    let start = unsafe { GetTickCount() };
    let deadline = Instant::now() + Duration::from_millis(40);
    while unsafe { GetTickCount() } == start && Instant::now() < deadline {
        pump_messages(Duration::from_millis(1));
    }
}

struct RefreshHost {
    hwnd: HWND,
    owner: HWND,
    edits: [HWND; 2],
}

impl RefreshHost {
    fn create(owner: HWND) -> Option<Self> {
        if !ensure_refresh_class() {
            return None;
        }
        // SAFETY: creates a 1x1 offscreen, fully transparent tool window owned
        // by our already-foreground window so no external app loses focus and
        // no visible flash appears.
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                REFRESH_CLASS,
                PCWSTR::null(),
                WS_POPUP,
                -32000,
                -32000,
                1,
                1,
                Some(owner),
                None,
                Some(module.into()),
                None,
            )
            .ok()?;
            if SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA).is_err() {
                let _ = DestroyWindow(hwnd);
                return None;
            }
            let make_edit = || {
                CreateWindowExW(
                    Default::default(),
                    w!("EDIT"),
                    PCWSTR::null(),
                    WS_CHILD | WS_VISIBLE,
                    0,
                    0,
                    1,
                    1,
                    Some(hwnd),
                    None,
                    Some(module.into()),
                    None,
                )
            };
            let Ok(e1) = make_edit() else {
                let _ = DestroyWindow(hwnd);
                return None;
            };
            let Ok(e2) = make_edit() else {
                let _ = DestroyWindow(hwnd);
                return None;
            };
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            Some(Self {
                hwnd,
                owner,
                edits: [e1, e2],
            })
        }
    }
}

impl Drop for RefreshHost {
    fn drop(&mut self) {
        // SAFETY: only restore our owner if our temporary host is still
        // foreground (never yank focus back if the user switched away), then
        // destroy the host and its child EDIT controls.
        unsafe {
            if GetForegroundWindow() == self.hwnd {
                let _ = SetForegroundWindow(self.owner);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn pulse_eudp_reload(dir: &Path) -> bool {
    let v1_path = dir.join(filename(Slot::Udp));
    let Some(v1_time) = file_mtime(&v1_path) else {
        return false;
    };
    let v2_path = dir.join(EUDP_CACHE_FILE);
    if file_mtime(&v2_path) == Some(v1_time) {
        return true;
    }
    let Some(owner) = own_foreground_window() else {
        return false;
    };
    let Some(host) = RefreshHost::create(owner) else {
        return false;
    };
    // Pulse 0 triggers ChsAdvancedDS::UDPEngine::ReloadEUDPFiles #1 (which
    // unmaps/deletes v2 and hits the DELETE_ON_CLOSE 0x80070002 quirk).
    // Pulse 1 on the next GetTickCount() tick completes CopyFileW(v1, v2) and
    // maps the fresh v2 into ctfmon.exe. Pulse 2 is a bounded retry safety net.
    for attempt in 0..3 {
        if attempt > 0 {
            wait_for_next_tick();
        }
        // SAFETY: child EDIT belongs to our own live thread-local RefreshHost.
        unsafe {
            let _ = SetFocus(Some(host.edits[attempt % 2]));
        }
        let budget = Duration::from_millis(if attempt == 0 { 60 } else { 120 });
        let deadline = Instant::now() + budget;
        while Instant::now() < deadline {
            pump_messages(Duration::from_millis(2));
            match file_mtime(&v2_path) {
                Some(t) if t == v1_time => return true,
                None if attempt == 0 => break,
                _ => {}
            }
        }
    }
    file_mtime(&v2_path) == Some(v1_time)
}

pub(super) fn notify(dir: &Path, changes: &Image) -> CommitReport {
    let has_udp_write = matches!(changes.get(&Slot::Udp), Some(Some(_)));
    let only_udp_write = has_udp_write && changes.len() == 1;
    let udp_observed = if has_udp_write {
        pulse_eudp_reload(dir)
    } else {
        false
    };
    let needs_udl_settle = changes.contains_key(&Slot::Udl);
    let status = if needs_udl_settle {
        inspect().unwrap_or(Status::Unknown)
    } else {
        Status::Absent
    };
    if needs_udl_settle && !matches!(status, Status::Absent) {
        thread::sleep(Duration::from_millis(80));
    }
    let reload = if only_udp_write && udp_observed {
        Reload::Observed
    } else {
        Reload::Pending
    };
    report(dir, changes, reload)
}

fn report(dir: &Path, changes: &Image, reload: Reload) -> CommitReport {
    let mut warning = None;
    for (&slot, bytes) in changes {
        if let Err(e) = verify(&dir.join(filename(slot)), bytes) {
            warning = Some(if e.kind == mspy_core::ErrorKind::Changed {
                "保存后检测到词库被再次改写，可能是输入法缓存写回。请重新加载并核对词库。".into()
            } else {
                "保存后无法复核词库内容，请重新加载并检查词库。".into()
            });
            break;
        }
    }
    CommitReport { reload, warning }
}

#[test]
fn late_write_and_readback_are_never_activation_signals() {
    let dir = std::env::temp_dir().join(format!(
        "mspy-reload-{:?}",
        windows::core::GUID::new().unwrap()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join(filename(Slot::Udl));
    let expected = Image::from([(Slot::Udl, Some(b"saved".as_slice().into()))]);
    fs::write(&path, b"saved").unwrap();
    let waiting = report(&dir, &expected, Reload::Pending);
    fs::write(&path, b"late overwrite").unwrap();
    let overwritten = report(&dir, &expected, Reload::Pending);
    fs::remove_file(&path).unwrap();
    fs::remove_dir(&dir).unwrap();
    assert_eq!(waiting.reload, Reload::Pending);
    assert_eq!(overwritten.reload, Reload::Pending);
    assert!(overwritten.warning.unwrap().contains("再次改写"));
}

#[test]
fn matching_eudp_cache_timestamp_is_observed_without_focus_steal() {
    let dir = std::env::temp_dir().join(format!(
        "mspy-reload-eudp-{:?}",
        windows::core::GUID::new().unwrap()
    ));
    fs::create_dir(&dir).unwrap();
    let v1 = dir.join(filename(Slot::Udp));
    let v2 = dir.join(EUDP_CACHE_FILE);
    fs::write(&v1, b"eudp-bytes").unwrap();
    fs::copy(&v1, &v2).unwrap();
    // Synchronize exact FILETIME on v2 to match v1 (like ChsAdvancedDS CopyFileW).
    let t1 = file_mtime(&v1).unwrap();
    assert_eq!(file_mtime(&v2), Some(t1));
    assert!(pulse_eudp_reload(&dir));
    let udp_only = Image::from([(Slot::Udp, Some(b"eudp-bytes".as_slice().into()))]);
    let r = notify(&dir, &udp_only);
    assert_eq!(r.reload, Reload::Observed);
    assert!(r.warning.is_none());

    // Mixed UDP + UDL commit stays Pending because UDL reload is not proven by v2.
    let udl = dir.join(filename(Slot::Udl));
    fs::write(&udl, b"udl-bytes").unwrap();
    let mixed = Image::from([
        (Slot::Udp, Some(b"eudp-bytes".as_slice().into())),
        (Slot::Udl, Some(b"udl-bytes".as_slice().into())),
    ]);
    let r_mixed = notify(&dir, &mixed);
    assert_eq!(r_mixed.reload, Reload::Pending);
    assert!(r_mixed.warning.is_none());

    fs::remove_file(&v1).unwrap();
    fs::remove_file(&v2).unwrap();
    fs::remove_file(&udl).unwrap();
    fs::remove_dir(&dir).unwrap();
}

#[test]
fn wait_for_next_tick_advances_system_tick() {
    // SAFETY: GetTickCount has no preconditions.
    let before = unsafe { GetTickCount() };
    wait_for_next_tick();
    let after = unsafe { GetTickCount() };
    assert_ne!(before, after);
}
