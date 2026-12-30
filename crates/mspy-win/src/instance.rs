use crate::{
    DesktopEvent, Launch,
    events::Pump,
    native::{Kernel, last_error, platform, win_error},
};
use mspy_core::{Error, ErrorKind, Result};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE, HLOCAL, LPARAM,
            LocalFree, WPARAM,
        },
        Security::{GetTokenInformation, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser},
        System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken},
        UI::WindowsAndMessaging::{
            FindWindowW, RegisterWindowMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW,
        },
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR},
};

// The workspace enables Win32_Security but not Win32_Security_Authorization.
// This is the advapi32 sddl.h signature using the same transparent ABI types.
#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertSidToStringSidW(sid: PSID, out: *mut PWSTR) -> BOOL;
}

pub(super) fn process_sid(process: HANDLE) -> Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: caller lends a live process handle. The token is returned to
    // this thread with TOKEN_QUERY only and closed on every exit.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.map_err(win_error)?;
    let token = Kernel(token);
    let mut size = 0;
    // SAFETY: the documented zero-length probe writes only the required size.
    if let Err(e) = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut size) }
        && e.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
    {
        return Err(win_error(e));
    }
    if (size as usize) < size_of::<TOKEN_USER>() {
        return Err(platform("无法读取用户标识"));
    }
    // A byte vector would not guarantee TOKEN_USER pointer alignment.
    let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
    let mut raw = PWSTR::null();
    // SAFETY: the aligned buffer spans at least size bytes. Its embedded
    // SID remains live until ConvertSidToStringSidW finishes copying it.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size,
            &mut size,
        )
        .map_err(win_error)?;
        let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        ConvertSidToStringSidW(sid, &mut raw)
            .ok()
            .map_err(win_error)?;
        let value = raw.to_string();
        let _ = LocalFree(Some(HLOCAL(raw.0.cast())));
        value.map_err(|_| platform("无法转换用户标识"))
    }
}

pub(super) fn current_sid() -> Result<String> {
    // SAFETY: pseudo handle borrowed in this process, never closed.
    process_sid(unsafe { GetCurrentProcess() })
}

pub(super) fn scope() -> Result<String> {
    current_sid().or_else(|e| {
        // Fallback is for object naming only. Never authorize a process
        // identity or claim a verified SID from an environment variable.
        let user = std::env::var_os("USERNAME")
            .filter(|s| !s.is_empty())
            .ok_or(e)?;
        let mut hash = DefaultHasher::new();
        std::env::var_os("USERDOMAIN").hash(&mut hash);
        user.hash(&mut hash);
        Ok(format!("user-{:016x}", hash.finish()))
    })
}

pub(super) const ACK: usize = 0x4d535059;
pub(super) fn register(name: &HSTRING) -> Result<u32> {
    // SAFETY: the HSTRING is NUL terminated for the duration of the call.
    let id = unsafe { RegisterWindowMessageW(name) };
    if id == 0 { Err(last_error()) } else { Ok(id) }
}
fn forward(class: &HSTRING, msg: u32, launch: Launch) -> Result<()> {
    let code = match launch {
        Launch::Main => 0,
        Launch::QuickAdd => 1,
        Launch::Tray => 2,
    };
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        // SAFETY: no application pointers cross processes. The ACK buffer
        // is local to SendMessageTimeoutW and is not passed to the receiver.
        if let Ok(hwnd) = unsafe { FindWindowW(class, PCWSTR::null()) } {
            let mut ack = 0;
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as u32;
            let sent = unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    msg,
                    WPARAM(code),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    remaining.clamp(1, 500),
                    Some(&mut ack),
                )
            };
            if sent.0 != 0 && ack == ACK {
                return Ok(());
            }
            // A timeout can still lead to delayed delivery. Don't duplicate it.
            break;
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(Error::new(ErrorKind::Busy, "已有实例未响应，请稍后重试。"))
}

pub struct Desktop {
    // Fields drop in order. Stop and join the pump before releasing the mutex.
    pump: Pump,
    rx: async_channel::Receiver<DesktopEvent>,
    _guard: Kernel,
}
impl Desktop {
    pub fn acquire(launch: Launch) -> Result<Option<Self>> {
        Self::acquire_scoped(launch, &scope()?)
    }
    fn acquire_scoped(launch: Launch, sid: &str) -> Result<Option<Self>> {
        let name = HSTRING::from(format!(r"Local\MSPY.Manager.{sid}"));
        let class = HSTRING::from(format!("MSPY.Manager.IPC.{sid}"));
        let ipc = register(&HSTRING::from(format!("MSPY.Manager.Launch.{sid}")))?;
        // SAFETY: default DACL, no initial ownership. Capture last error
        // immediately, before allocations or any further Windows call.
        let (guard, exists) = unsafe {
            let handle = CreateMutexW(None, false, &name).map_err(win_error)?;
            (Kernel(handle), GetLastError() == ERROR_ALREADY_EXISTS)
        };
        if exists {
            forward(&class, ipc, launch)?;
            return Ok(None);
        }
        if launch == Launch::QuickAdd {
            crate::focus::capture_quick_add_return();
        }
        let (tx, rx) = async_channel::unbounded();
        let pump = Pump::start(class, ipc, tx)?;
        Ok(Some(Self {
            pump,
            rx,
            _guard: guard,
        }))
    }
    pub fn events(&self) -> async_channel::Receiver<DesktopEvent> {
        self.rx.clone()
    }
    pub fn configure(&self, tray: bool, quick_add_hotkey: bool) -> Result<()> {
        self.pump.configure(tray, quick_add_hotkey)
    }
}

#[test]
fn isolated_desktop_handoff_and_shutdown() {
    let key = format!("Test.{}.{}", current_sid().unwrap(), std::process::id());
    let first = Desktop::acquire_scoped(Launch::Main, &key)
        .unwrap()
        .unwrap();
    first.configure(false, false).unwrap();
    for launch in [Launch::QuickAdd, Launch::Main, Launch::Tray] {
        assert!(Desktop::acquire_scoped(launch, &key).unwrap().is_none());
        let event = std::iter::from_fn(|| first.events().try_recv().ok())
            .find(|event| matches!(event, DesktopEvent::Open(_)));
        assert!(matches!(event,Some(DesktopEvent::Open(l)) if l==launch));
    }
    drop(first);
    assert!(
        Desktop::acquire_scoped(Launch::Main, &key)
            .unwrap()
            .is_some()
    );
}
