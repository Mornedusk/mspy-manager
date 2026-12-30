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
    ExportUdlDat,
    ExportUdlText,
    ExportUdlRime,
    ExportBundle,
    ImportBundle,
}

#[cfg(windows)]
mod appearance;
#[cfg(windows)]
mod apply;
#[cfg(windows)]
mod dialogs;
#[cfg(windows)]
mod discovery;
#[cfg(windows)]
mod events;
#[cfg(windows)]
mod focus;
#[cfg(windows)]
mod instance;
#[cfg(windows)]
mod native;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod reload;
#[cfg(windows)]
mod tray;

#[cfg(windows)]
pub use {
    appearance::{appearance, decorate},
    dialogs::{choose_file, choose_file_async, show_error},
    discovery::{data_root, discover},
    focus::{clear_quick_add_return, restore_quick_add_return},
    instance::Desktop,
};

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::*;
