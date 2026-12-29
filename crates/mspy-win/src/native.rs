//! Ownership and error translation shared by the Win32 adapters.
use mspy_core::{Error, ErrorKind, Result};
use raw_window_handle::{RawWindowHandle, WindowHandle};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND},
        System::Com::CoTaskMemFree,
    },
    core::PWSTR,
};

pub(crate) fn platform(message: &str) -> Error {
    Error::new(ErrorKind::Platform, message)
}

pub(crate) fn win_error(e: windows::core::Error) -> Error {
    let hr = e.code().0 as u32;
    let code = if hr >> 16 == 0x8007 { hr & 0xffff } else { hr };
    let kind = match code {
        5 => ErrorKind::Denied,
        32 | 33 => ErrorKind::Busy,
        _ => ErrorKind::Platform,
    };
    Error::with_os_code(kind, e.message(), code)
}

pub(crate) fn last_error() -> Error {
    win_error(windows::core::Error::from_thread())
}

pub(crate) fn hwnd(owner: WindowHandle<'_>) -> Result<HWND> {
    match owner.as_raw() {
        RawWindowHandle::Win32(h) => Ok(HWND(h.hwnd.get() as _)),
        _ => Err(platform("需要有效的 Windows 窗口句柄")),
    }
}

/// Unique ownership of a kernel handle returned by Create*, Open* or Toolhelp.
/// Never wrap a borrowed handle or the current-process pseudo handle.
pub(crate) struct Kernel(pub HANDLE);
impl Drop for Kernel {
    fn drop(&mut self) {
        // SAFETY: the owned handle has a single closing path.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// A shell out parameter can own memory even when the HRESULT is a failure.
#[derive(Default)]
pub(crate) struct TaskPath(PWSTR);

impl TaskPath {
    pub(crate) fn out(&mut self) -> *mut PWSTR {
        &mut self.0
    }

    pub(crate) fn to_path(&self) -> Result<PathBuf> {
        if self.0.is_null() {
            return Err(platform("Windows 未返回文件路径"));
        }
        // SAFETY: only shell calls returning a terminated task allocation
        // populate the pointer. Copy all code units before the guard drops.
        Ok(OsString::from_wide(unsafe { self.0.as_wide() }).into())
    }
}
impl Drop for TaskPath {
    fn drop(&mut self) {
        // SAFETY: a null pointer is a no-op, otherwise this guard is the sole owner.
        unsafe { CoTaskMemFree(Some(self.0.0.cast())) }
    }
}

/// # Safety
/// Takes ownership of a NUL-terminated string allocated by the COM task allocator.
pub(crate) unsafe fn take_path(raw: PWSTR) -> Result<PathBuf> {
    TaskPath(raw).to_path()
}
