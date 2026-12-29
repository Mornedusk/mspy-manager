use crate::{
    DesktopEvent, Launch,
    appearance::accent,
    native::{platform, win_error},
};
use mspy_core::{ErrorKind, Result};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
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
    core::w,
};

pub(super) const CALLBACK: u32 = WM_APP + 10;
pub(super) const ID: usize = 1;

struct Icon(HICON);
#[test]
fn private_icon_creation() {
    let icon = Icon::new().unwrap();
    assert!(!icon.0.is_invalid());
}

#[test]
fn glyph_has_top_down_rows() {
    use windows::Win32::Graphics::Gdi::{DeleteObject, GetBitmapBits};
    let icon = Icon::new().unwrap();
    let mut info = ICONINFO::default();
    let mut pixels = [0u32; 32 * 32];
    // SAFETY: GetIconInfo gives us two owned bitmaps. Read at most the
    // buffer length and release both copies before checking the pixels.
    let count = unsafe {
        GetIconInfo(icon.0, &mut info).unwrap();
        let count = GetBitmapBits(
            info.hbmColor,
            size_of_val(&pixels) as i32,
            pixels.as_mut_ptr().cast(),
        );
        let _ = DeleteObject(info.hbmMask.into());
        let _ = DeleteObject(info.hbmColor.into());
        count
    };
    assert_eq!(count as usize, size_of_val(&pixels));
    // Row 9 is the upper horizontal stroke. Its mirror lies below the glyph.
    assert_eq!(pixels[9 * 32 + 10], 0xffffffff);
    assert_eq!(pixels[22 * 32 + 10], pixels[23 * 32 + 10]);
}
impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: this is a private CreateIcon result, never a shared resource.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}
impl Icon {
    fn new() -> Result<Self> {
        let color = accent().unwrap_or(0x0067c0);
        let mut pixels = [0u32; 32 * 32];
        let mut mask = [0u8; 32 * 4];
        // Top-down BGRA image. A white 中 on a rounded accent tile, with
        // a monochrome AND mask for shells that ignore the alpha channel.
        for y in 0usize..32 {
            for x in 0usize..32 {
                let row = y;
                let dx = x.abs_diff(x.clamp(8, 23));
                let dy = y.abs_diff(y.clamp(8, 23));
                if dx * dx + dy * dy > 49 {
                    mask[row * 4 + x / 8] |= 0x80 >> (x % 8);
                    continue;
                }
                let ink = ((6..26).contains(&x)
                    && (9..22).contains(&y)
                    && (!(9..23).contains(&x) || !(12..19).contains(&y)))
                    || ((14..18).contains(&x) && (5..27).contains(&y));
                pixels[row * 32 + x] = if ink { 0xffffffff } else { 0xff000000 | color };
            }
        }
        // SAFETY: 32 rows with DWORD-aligned strides of 4 and 128 bytes.
        // CreateIcon copies both arrays synchronously.
        unsafe { CreateIcon(None, 32, 32, 1, 32, mask.as_ptr(), pixels.as_ptr().cast()) }
            .map(Self)
            .map_err(win_error)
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
            1 => Some(DesktopEvent::Open(Launch::Main)),
            2 => Some(DesktopEvent::Open(Launch::QuickAdd)),
            3 => Some(DesktopEvent::Quit),
            _ => None,
        })
    }
}
