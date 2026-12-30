use crate::{
    DesktopEvent, Launch,
    instance::{ACK, register},
    native::{last_error, platform, win_error},
    tray::{self, Controls},
};
use mspy_core::{Error, ErrorKind, Result};
use std::{
    cell::{Cell, OnceCell, RefCell},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{
            HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WAIT_FAILED, WAIT_OBJECT_0, WPARAM,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{CreateEventW, INFINITE, SetEvent},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, PCWSTR},
};

const CONFIGURE: u32 = WM_APP + 20;
const SHUTDOWN: u32 = WM_APP + 21;

struct Request {
    tray: bool,
    hotkey: bool,
    result: mpsc::Sender<Result<()>>,
}
struct Shared {
    request: Mutex<Option<Request>>,
    stopping: AtomicBool,
    stop: OwnedHandle,
}
impl Shared {
    fn new() -> Result<Self> {
        // SAFETY: unnamed manual-reset event, non-inheritable, initially unset.
        let event =
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(win_error)?;
        Ok(Self {
            request: Mutex::default(),
            stopping: AtomicBool::new(false),
            // SAFETY: transfer sole ownership of the event to this guard.
            stop: unsafe { OwnedHandle::from_raw_handle(event.0) },
        })
    }

    fn stop_handle(&self) -> HANDLE {
        HANDLE(self.stop.as_raw_handle())
    }
}
pub(super) struct Pump {
    thread: Option<thread::JoinHandle<()>>,
    hwnd: HWND,
    shared: Arc<Shared>,
}

impl Pump {
    pub fn start(
        class: HSTRING,
        ipc: u32,
        tx: async_channel::Sender<DesktopEvent>,
    ) -> Result<Self> {
        let (ready, started) = mpsc::channel();
        let shared = Arc::new(Shared::new()?);
        let worker = shared.clone();
        let thread = thread::Builder::new()
            .name("mspy-desktop".into())
            .spawn(move || {
                if let Err(e) = run(class, ipc, tx, worker, &ready) {
                    let _ = ready.send(Err(e));
                }
            })?;
        match started
            .recv()
            .unwrap_or_else(|_| Err(platform("消息线程启动失败")))
        {
            Ok(hwnd) => Ok(Self {
                thread: Some(thread),
                hwnd: HWND(hwnd as _),
                shared,
            }),
            Err(e) => {
                let _ = thread.join();
                Err(e)
            }
        }
    }
    pub fn configure(&self, tray: bool, hotkey: bool) -> Result<()> {
        self.configure_with_timeout(tray, hotkey, Duration::from_secs(3))
    }
    fn configure_with_timeout(&self, tray: bool, hotkey: bool, timeout: Duration) -> Result<()> {
        let (result, rx) = mpsc::channel();
        {
            let mut pending = self
                .shared
                .request
                .lock()
                .map_err(|_| platform("桌面设置不可用"))?;
            if pending.is_some() {
                return Err(platform("正在更新桌面设置"));
            }
            *pending = Some(Request {
                tray,
                hotkey,
                result,
            });
            // SAFETY: only a wakeup crosses the thread boundary. The pending
            // command is owned Rust data, never a pointer in the window message.
            if let Err(e) =
                unsafe { PostMessageW(Some(self.hwnd), CONFIGURE, WPARAM(0), LPARAM(0)) }
            {
                *pending = None;
                return Err(win_error(e));
            }
        }
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(platform("桌面消息线程已停止")),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Only one caller owns this pump. The dispatcher takes the
                // request before entering any shell call, releasing the lock.
                if let Ok(mut pending) = self.shared.request.lock() {
                    pending.take();
                }
                Err(Error::new(
                    ErrorKind::Busy,
                    "更新桌面设置超时，请稍后重试。",
                ))
            }
        }
    }
}
impl Drop for Pump {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::Release);
        // SAFETY: wake TrackPopupMenu's nested loop via the window. The
        // main loop also waits on our event, independent of queue capacity.
        unsafe {
            if PostMessageW(Some(self.hwnd), SHUTDOWN, WPARAM(0), LPARAM(0)).is_err() {
                let _ = SendNotifyMessageW(self.hwnd, SHUTDOWN, WPARAM(0), LPARAM(0));
            }
            let _ = SetEvent(self.shared.stop_handle());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// One hidden top-level window per dedicated thread. No raw user-data pointer
// in GWLP_USERDATA, and no RefCell borrow held over the menu's nested pump.
thread_local! {static STATE:OnceCell<State>=const{OnceCell::new()};}
struct State {
    ipc: u32,
    taskbar: u32,
    tx: async_channel::Sender<DesktopEvent>,
    shared: Arc<Shared>,
    controls: RefCell<Controls>,
    menu: Cell<bool>,
    closed: Cell<bool>,
}
impl State {
    fn close(&self, hwnd: HWND) {
        if self.closed.get() {
            return;
        }
        if let Ok(mut controls) = self.controls.try_borrow_mut() {
            self.closed.set(true);
            controls.shutdown(hwnd);
        } else {
            // A nested window dispatch interrupted a shell operation. Let
            // that call unwind before retrying on this same thread.
            // SAFETY: the hidden window is still owned by this thread.
            unsafe {
                let _ = PostMessageW(Some(hwnd), SHUTDOWN, WPARAM(0), LPARAM(0));
            }
            return;
        }
        // SAFETY: no registered hotkey, icon, or active menu remains.
        // Destroy the owner before ending its dedicated message loop.
        unsafe {
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
        }
    }
    fn emit(&self, event: DesktopEvent) -> bool {
        self.tx.try_send(event).is_ok()
    }
    fn callback(&self, hwnd: HWND, event: u32) {
        if !self.controls.try_borrow().is_ok_and(|c| c.tray()) {
            return;
        }
        match event {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK | windows::Win32::UI::Shell::NIN_SELECT => {
                crate::focus::clear_quick_add_return();
                self.emit(DesktopEvent::Open(Launch::Main));
            }
            WM_RBUTTONUP | WM_CONTEXTMENU if !self.menu.replace(true) => {
                match tray::menu(hwnd) {
                    Ok(Some(event)) => {
                        self.emit(event);
                    }
                    Err(e) => {
                        self.emit(DesktopEvent::Warning(e.message));
                    }
                    _ => {}
                }
                self.menu.set(false);
                if self.shared.stopping.load(Ordering::Acquire) {
                    self.close(hwnd);
                }
            }
            _ => {}
        }
    }

    fn handle(&self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            id if id == self.ipc => {
                let launch = match (wp.0, lp.0) {
                    (0, 0) => {
                        crate::focus::clear_quick_add_return();
                        Launch::Main
                    }
                    (1, 0) => {
                        crate::focus::capture_quick_add_return();
                        Launch::QuickAdd
                    }
                    (2, 0) => Launch::Tray,
                    _ => return Some(LRESULT(0)),
                };
                return Some(LRESULT(if self.emit(DesktopEvent::Open(launch)) {
                    ACK as isize
                } else {
                    0
                }));
            }
            id if id == self.taskbar => {
                if let Ok(mut controls) = self.controls.try_borrow_mut()
                    && let Err(e) = controls.restart(hwnd)
                {
                    self.emit(DesktopEvent::Warning(e.message));
                    self.emit(DesktopEvent::Open(Launch::Main));
                }
            }
            WM_HOTKEY if wp.0 == 1 && self.controls.try_borrow().is_ok_and(|c| c.hotkey()) => {
                crate::focus::capture_quick_add_return();
                self.emit(DesktopEvent::Open(Launch::QuickAdd));
            }
            WM_THEMECHANGED | WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                self.emit(DesktopEvent::AppearanceChanged);
            }
            tray::CALLBACK if wp.0 == tray::ID => self.callback(hwnd, lp.0 as u32),
            CONFIGURE => {
                let request = self.shared.request.lock().ok().and_then(|mut q| q.take());
                if let Some(r) = request {
                    let result = self
                        .controls
                        .try_borrow_mut()
                        .map_err(|_| platform("桌面设置正在更新"))
                        .and_then(|mut c| c.configure(hwnd, r.tray, r.hotkey));
                    let _ = r.result.send(result);
                }
            }
            SHUTDOWN if self.shared.stopping.load(Ordering::Acquire) => {
                if self.menu.get() {
                    // SAFETY: this thread owns the menu. Its callback closes
                    // the window once TrackPopupMenu has actually returned.
                    unsafe {
                        let _ = EndMenu();
                    }
                } else {
                    self.close(hwnd);
                }
            }
            WM_CLOSE => {} // A stray WM_CLOSE must not strand the primary.
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    std::panic::catch_unwind(|| {
        STATE
            .try_with(|slot| slot.get().and_then(|s| s.handle(hwnd, msg, wp, lp)))
            .ok()
            .flatten()
            .unwrap_or_else(|| {
                // SAFETY: unhandled messages are passed through unchanged.
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            })
    })
    .unwrap_or(LRESULT(0))
}

fn run(
    class: HSTRING,
    ipc: u32,
    tx: async_channel::Sender<DesktopEvent>,
    shared: Arc<Shared>,
    ready: &mpsc::Sender<Result<usize>>,
) -> Result<()> {
    let taskbar = register(&HSTRING::from("TaskbarCreated"))?;
    STATE
        .with(|slot| {
            slot.set(State {
                ipc,
                taskbar,
                tx,
                shared: shared.clone(),
                controls: RefCell::default(),
                menu: Cell::new(false),
                closed: Cell::new(false),
            })
        })
        .map_err(|_| platform("消息窗口已初始化"))?;
    // SAFETY: null module name borrows the executable, never FreeLibrary it.
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }.map_err(win_error)?.0);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance,
        lpszClassName: windows::core::PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: valid static callback and module. The class name lives through
    // UnregisterClassW. No parent or WS_VISIBLE: broadcasts reach this window.
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(last_error());
    }
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            &class,
            &class,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    };
    let result = window.map_err(win_error).map(|hwnd| {
        // SAFETY: the window is owned by this thread. Only the numeric ID is
        // sent to the controller for posting messages. Dispatch initialized
        // MSGs only. A failed startup or loop error also requires cleanup.
        unsafe {
            if ready.send(Ok(hwnd.0 as usize)).is_ok() {
                let mut msg = MSG::default();
                let handles = [shared.stop_handle()];
                loop {
                    // Check the stop event even under a continuous flood of
                    // messages. Never block in GetMessage after a spurious wake.
                    match MsgWaitForMultipleObjectsEx(
                        Some(&handles),
                        INFINITE,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    ) {
                        WAIT_OBJECT_0 => break,
                        WAIT_FAILED => {
                            STATE.with(|cell| {
                                if let Some(s) = cell.get() {
                                    s.emit(DesktopEvent::Warning("桌面消息循环异常退出".into()));
                                }
                            });
                            break;
                        }
                        _ => {
                            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                                continue;
                            }
                            if msg.message == WM_QUIT {
                                break;
                            }
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
            }
            STATE.with(|cell| {
                if let Some(s) = cell.get() {
                    s.close(hwnd)
                }
            });
        }
    });
    // SAFETY: window destruction has completed, even on startup failure.
    unsafe {
        let _ = UnregisterClassW(&class, Some(instance));
    }
    result
}

#[test]
fn unclaimed_configuration_expires_and_stop_event_wakes_idle_pump() {
    let class = HSTRING::from(format!(
        "MSPY.Test.{:?}",
        windows::core::GUID::new().unwrap()
    ));
    let (tx, rx) = async_channel::unbounded();
    let mut pump = Pump::start(class, WM_APP + 30, tx).unwrap();
    // Redirect both posted messages to a private window that never dispatches
    // them. Only the independent event can wake the real desktop loop.
    // SAFETY: system class, no application data, owned by this test thread.
    let sink = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            PCWSTR::null(),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    }
    .unwrap();
    pump.hwnd = sink;
    let err = pump
        .configure_with_timeout(false, false, Duration::from_millis(10))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Busy);
    assert!(pump.shared.request.lock().unwrap().is_none());
    drop(pump);
    assert!(rx.is_closed());
    // SAFETY: created on this thread and no longer used by the pump.
    unsafe { DestroyWindow(sink) }.unwrap();
}
