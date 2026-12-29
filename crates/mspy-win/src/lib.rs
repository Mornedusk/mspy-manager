use std::path::PathBuf;

use mspy_core::{Error, ErrorKind, LiveIme, Result};
use raw_window_handle::WindowHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    Main,
    QuickAdd,
    Tray,
}

#[derive(Clone, Debug)]
pub enum DesktopEvent {
    Open(Launch),
    AppearanceChanged,
    Quit,
    Warning(String),
}

#[derive(Clone, Copy, Debug)]
pub struct Appearance {
    pub dark: bool,
    pub high_contrast: bool,
    pub transparency: bool,
    pub accent_rgb: Option<u32>,
    pub system_colors: Option<SystemColors>,
}

#[derive(Clone, Copy, Debug)]
pub struct SystemColors {
    pub window: u32,
    pub text: u32,
    pub highlight: u32,
    pub highlight_text: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    Solid,
    Mica,
    Acrylic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    ImportPhrases,
    ImportPack,
    ExportDat,
    ExportText,
    ExportSogou,
    ExportRime,
}

pub struct Desktop {
    rx: async_channel::Receiver<DesktopEvent>,
}

impl Desktop {
    pub fn acquire(_launch: Launch) -> Result<Option<Self>> {
        let (_tx, rx) = async_channel::bounded(16);
        Ok(Some(Self { rx }))
    }

    pub fn events(&self) -> async_channel::Receiver<DesktopEvent> {
        self.rx.clone()
    }

    pub fn configure(&self, _tray: bool, _quick_add_hotkey: bool) -> Result<()> {
        Err(Error::new(
            ErrorKind::Unsupported,
            "mspy-win desktop configure not yet implemented",
        ))
    }
}

pub fn data_root() -> Result<PathBuf> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "mspy-win data_root not yet implemented",
    ))
}

pub fn discover() -> Result<Box<dyn LiveIme>> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "mspy-win discover not yet implemented",
    ))
}

pub fn appearance() -> Result<Appearance> {
    Ok(Appearance {
        dark: false,
        high_contrast: false,
        transparency: true,
        accent_rgb: None,
        system_colors: None,
    })
}

pub fn decorate(_owner: WindowHandle<'_>, _dark: bool, _material: Backdrop) -> Result<Backdrop> {
    Ok(Backdrop::Solid)
}

pub fn choose_file(_owner: WindowHandle<'_>, _dialog: Dialog) -> Result<Option<PathBuf>> {
    Ok(None)
}

pub fn show_error(message: &str) {
    eprintln!("MSPY Manager Error: {message}");
}
