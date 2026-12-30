use crate::{Appearance, Backdrop, DesktopEvent, Dialog, Launch};
use mspy_core::{Error, ErrorKind, LiveIme, Result};
use raw_window_handle::WindowHandle;
use std::path::PathBuf;

fn unavailable<T>() -> Result<T> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "需要 Windows 11 和微软拼音",
    ))
}
pub struct Desktop {
    rx: async_channel::Receiver<DesktopEvent>,
}
impl Desktop {
    pub fn acquire(_: Launch) -> Result<Option<Self>> {
        unavailable()
    }
    pub fn events(&self) -> async_channel::Receiver<DesktopEvent> {
        self.rx.clone()
    }
    pub fn configure(&self, _: bool, _: bool) -> Result<()> {
        unavailable()
    }
}
pub fn data_root() -> Result<PathBuf> {
    unavailable()
}
pub fn discover() -> Result<Box<dyn LiveIme>> {
    unavailable()
}
pub fn appearance() -> Result<Appearance> {
    unavailable()
}
pub fn decorate(_: WindowHandle<'_>, _: bool, _: Backdrop) -> Result<Backdrop> {
    unavailable()
}
pub fn choose_file(_: WindowHandle<'_>, _: Dialog) -> Result<Option<PathBuf>> {
    unavailable()
}
pub fn choose_file_async(
    _: WindowHandle<'_>,
    _: Dialog,
) -> async_channel::Receiver<Result<Option<PathBuf>>> {
    let (tx, rx) = async_channel::bounded(1);
    let _ = tx.try_send(unavailable());
    rx
}
pub fn show_error(message: &str) {
    eprintln!("{message}");
}
pub fn clear_quick_add_return() {}
pub fn restore_quick_add_return() {}
