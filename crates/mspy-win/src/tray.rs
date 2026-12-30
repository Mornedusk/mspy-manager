use crate::{
    DesktopEvent, Launch,
    native::{platform, win_error},
};
use mspy_core::{ErrorKind, Result};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
            },
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
                NOTIFYICON_VERSION, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

pub(super) const CALLBACK: u32 = WM_APP + 10;
pub(super) const ID: usize = 1;
const ICON_RES_ID: PCWSTR = PCWSTR(std::ptr::without_provenance(1));
const FALLBACK_PNG: &[u8] = include_bytes!("../../../assets/icon_64.png");

struct Icon(HICON);
#[test]
fn private_icon_creation() {
    let icon = Icon::new().unwrap();
    assert!(!icon.0.is_invalid());
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: this is a private owned HICON from LoadImageW(LR_DEFAULTCOLOR)
        // or CreateIconFromResourceEx, never a shared resource.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}

pub(crate) fn apply_window_icons(hwnd: HWND) {
    // SAFETY: loading shared icon resources from the current module does not
    // require destroying the returned handles; SendMessageW applies them synchronously.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let small_cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let small_cy = GetSystemMetrics(SM_CYSMICON).max(16);
        if let Ok(small) = LoadImageW(
            Some(module.into()),
            ICON_RES_ID,
            IMAGE_ICON,
            small_cx,
            small_cy,
            LR_SHARED,
        ) {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(small.0 as isize)),
            );
        }
        let big_cx = GetSystemMetrics(SM_CXICON).max(32);
        let big_cy = GetSystemMetrics(SM_CYICON).max(32);
        if let Ok(big) = LoadImageW(
            Some(module.into()),
            ICON_RES_ID,
            IMAGE_ICON,
            big_cx,
            big_cy,
            LR_SHARED,
        ) {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(big.0 as isize)),
            );
        }
    }
}

impl Icon {
    fn new() -> Result<Self> {
        // SAFETY: GetSystemMetrics and LoadImageW read system metrics and our
        // embedded icon resource (ID 1) without sharing it; fallback decodes the
        // embedded PNG icon bytes via CreateIconFromResourceEx.
        unsafe {
            let cx = GetSystemMetrics(SM_CXSMICON).max(16);
            let cy = GetSystemMetrics(SM_CYSMICON).max(16);
            if let Ok(module) = GetModuleHandleW(None)
                && let Ok(handle) = LoadImageW(
                    Some(module.into()),
                    ICON_RES_ID,
                    IMAGE_ICON,
                    cx,
                    cy,
                    LR_DEFAULTCOLOR,
                )
            {
                return Ok(Self(HICON(handle.0)));
            }
            CreateIconFromResourceEx(FALLBACK_PNG, true, 0x0003_0000, cx, cy, LR_DEFAULTCOLOR)
                .map(Self)
                .map_err(win_error)
        }
    }
    fn data(&self, hwnd: HWND) -> NOTIFYICONDATAW {
        let mut tip = [0u16; 128];
        for (unit, c) in tip.iter_mut().zip("微软拼音词库管理器".encode_utf16()) {
            *unit = c;
        }
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: ID as u32,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: self.0,
            szTip: tip,
            ..Default::default()
        }
    }
    fn add(&self, hwnd: HWND) -> Result<()> {
        let mut data = self.data(hwnd);
        // SAFETY: the icon remains owned throughout its registration. Use
        // the standard callback layout (wParam = ID, lParam = event).
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                return Err(platform("无法添加任务栏托盘图标，请检查资源管理器。"));
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
        Ok(())
    }
    fn remove(&self, hwnd: HWND) -> Result<()> {
        // SAFETY: the same HWND and ID identify this icon until window teardown.
        if unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data(hwnd)) }.as_bool() {
            Ok(())
        } else {
            Err(platform("无法移除任务栏托盘图标"))
        }
    }
}

#[derive(Default)]
pub(super) struct Controls {
    icon: Option<Icon>,
    installed: bool,
    hotkey: bool,
}

impl Controls {
    fn set_hotkey(&mut self, hwnd: HWND, on: bool) -> Result<()> {
        if self.hotkey == on {
            return Ok(());
        }
        // SAFETY: called only by the thread owning hwnd and registration ID 1.
        unsafe {
            if on {
                RegisterHotKey(
                    Some(hwnd),
                    1,
                    MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                    u32::from(b'P'),
                )
                .map_err(|e| {
                    let mut err = win_error(e);
                    err.kind = ErrorKind::Busy;
                    err.message =
                        "无法注册 Alt+Shift+P，快捷键可能已被占用。仍可手动快速添加短语。".into();
                    err
                })?;
            } else {
                UnregisterHotKey(Some(hwnd), 1).map_err(win_error)?;
            }
        }
        self.hotkey = on;
        Ok(())
    }
    fn set_tray(&mut self, hwnd: HWND, on: bool) -> Result<()> {
        if on && !self.installed {
            if let Some(icon) = &self.icon {
                icon.add(hwnd)?;
            } else {
                let icon = Icon::new()?;
                icon.add(hwnd)?;
                self.icon = Some(icon);
            }
            self.installed = true;
        } else if !on {
            if let Some(icon) = &self.icon
                && self.installed
            {
                icon.remove(hwnd)?;
            }
            self.installed = false;
            self.icon = None;
        }
        Ok(())
    }
    pub fn configure(&mut self, hwnd: HWND, tray: bool, hotkey: bool) -> Result<()> {
        let previous = self.hotkey;
        self.set_hotkey(hwnd, hotkey)?;
        if let Err(mut e) = self.set_tray(hwnd, tray) {
            if let Err(rollback) = self.set_hotkey(hwnd, previous) {
                e.message
                    .push_str(&format!("。快捷键恢复失败。{}", rollback.message));
            }
            return Err(e);
        }
        Ok(())
    }
    pub fn restart(&mut self, hwnd: HWND) -> Result<()> {
        self.installed = false;
        if self.icon.is_some() {
            self.set_tray(hwnd, true)?;
        }
        Ok(())
    }
    pub fn shutdown(&mut self, hwnd: HWND) {
        let _ = self.set_hotkey(hwnd, false);
        let _ = self.set_tray(hwnd, false);
        self.icon = None;
    }
    pub fn tray(&self) -> bool {
        self.installed
    }
    pub fn hotkey(&self) -> bool {
        self.hotkey
    }
}

struct Popup(HMENU);
impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: TrackPopupMenu has returned and this menu has no other owner.
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

pub(super) fn menu(hwnd: HWND) -> Result<Option<DesktopEvent>> {
    // SAFETY: the menu and hidden owner live for the entire modal loop.
    // All labels are static strings. TPM_RETURNCMD returns a command ID.
    unsafe {
        let menu = Popup(CreatePopupMenu().map_err(win_error)?);
        AppendMenuW(menu.0, MF_STRING, 1, w!("打开主窗口")).map_err(win_error)?;
        AppendMenuW(menu.0, MF_STRING, 2, w!("快速添加短语 (Alt+Shift+P)")).map_err(win_error)?;
        AppendMenuW(menu.0, MF_SEPARATOR, 0, w!("")).map_err(win_error)?;
        AppendMenuW(menu.0, MF_STRING, 3, w!("退出")).map_err(win_error)?;
        let mut point = POINT::default();
        GetCursorPos(&mut point).map_err(win_error)?;
        let caller = GetForegroundWindow();
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        Ok(match cmd.0 {
            1 => {
                crate::focus::clear_quick_add_return();
                Some(DesktopEvent::Open(Launch::Main))
            }
            2 => {
                crate::focus::note_quick_add_return_from(caller);
                Some(DesktopEvent::Open(Launch::QuickAdd))
            }
            3 => Some(DesktopEvent::Quit),
            _ => None,
        })
    }
}
