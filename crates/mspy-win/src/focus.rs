//! Captures and restores the external foreground window around Quick Add so
//! closing the popup never pulls a background or tray-resident main window to
//! the front.
use std::{ffi::c_void, sync::Mutex};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    UI::WindowsAndMessaging::*,
};

#[derive(Clone, Copy, Default)]
struct QuickReturn {
    external: bool,
    hwnd: usize,
}

static QUICK_RETURN: Mutex<QuickReturn> = Mutex::new(QuickReturn {
    external: false,
    hwnd: 0,
});

fn is_external(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut pid = 0u32;
    // SAFETY: IsWindow and GetWindowThreadProcessId safely inspect any HWND.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid != 0 && pid != std::process::id()
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: DWMWA_CLOAKED writes a 4-byte u32 mask.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    }
}

fn is_activatable(hwnd: HWND) -> bool {
    if !is_external(hwnd) {
        return false;
    }
    let mut rect = RECT::default();
    // SAFETY: querying visibility, iconic state, extended styles, and bounds
    // is safe for a validated HWND.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || is_cloaked(hwnd) {
            return false;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
        GetWindowRect(hwnd, &mut rect).is_ok() && rect.right > rect.left && rect.bottom > rect.top
    }
}

fn is_top_level_app_window(hwnd: HWND) -> bool {
    if !is_activatable(hwnd) {
        return false;
    }
    // SAFETY: GetWindowLongW and GetWindow safely query window flags and owner.
    unsafe {
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return false;
        }
        GetWindow(hwnd, GW_OWNER).is_err()
            || GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| owner.0.is_null())
    }
}

fn fallback_external_window() -> Option<HWND> {
    // SAFETY: enumerating top-level windows in Z-order via GetTopWindow/GetWindow
    // with a bounded step cap avoids infinite loops on concurrent Z-order edits.
    unsafe {
        let mut current = GetTopWindow(None).ok();
        for _ in 0..256 {
            let Some(hwnd) = current else {
                break;
            };
            if hwnd.0.is_null() {
                break;
            }
            if is_top_level_app_window(hwnd) {
                return Some(hwnd);
            }
            current = GetWindow(hwnd, GW_HWNDNEXT).ok();
        }
        let shell = GetShellWindow();
        if is_external(shell) {
            return Some(shell);
        }
    }
    None
}

pub(crate) fn note_quick_add_return_from(hwnd: HWND) {
    let next = if is_external(hwnd) {
        QuickReturn {
            external: true,
            hwnd: hwnd.0 as usize,
        }
    } else {
        QuickReturn::default()
    };
    if let Ok(mut guard) = QUICK_RETURN.lock() {
        *guard = next;
    }
}

pub(crate) fn capture_quick_add_return() {
    // SAFETY: GetForegroundWindow takes no pointers and returns a handle or null.
    let foreground = unsafe { GetForegroundWindow() };
    note_quick_add_return_from(foreground);
}

pub fn clear_quick_add_return() {
    if let Ok(mut guard) = QUICK_RETURN.lock() {
        *guard = QuickReturn::default();
    }
}

pub fn restore_quick_add_return() {
    let saved = QUICK_RETURN
        .lock()
        .map(|mut guard| std::mem::take(&mut *guard))
        .unwrap_or_default();
    if !saved.external {
        return;
    }
    let target = if saved.hwnd != 0 {
        let hwnd = HWND(saved.hwnd as *mut c_void);
        if is_activatable(hwnd) {
            Some(hwnd)
        } else {
            fallback_external_window()
        }
    } else {
        fallback_external_window()
    };
    if let Some(hwnd) = target {
        // SAFETY: target was just verified as a live external window.
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

#[test]
fn own_window_is_not_recorded_as_external() {
    clear_quick_add_return();
    // SAFETY: create a temporary hidden window owned by the current process.
    let own = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::PCWSTR::null(),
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
    note_quick_add_return_from(own);
    let saved = *QUICK_RETURN.lock().unwrap();
    assert!(!saved.external);
    assert_eq!(saved.hwnd, 0);
    // SAFETY: owned by this test thread.
    unsafe { DestroyWindow(own) }.unwrap();
}
