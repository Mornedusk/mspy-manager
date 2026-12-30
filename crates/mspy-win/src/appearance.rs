use crate::{
    Appearance, Backdrop, SystemColors,
    native::{hwnd, win_error},
    registry::personalize,
};
use mspy_core::Result;
use raw_window_handle::WindowHandle;
use windows::{
    UI::ViewManagement::{UIColorType, UISettings},
    Win32::{
        Graphics::{
            Dwm::*,
            Gdi::{
                COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
            },
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    },
    core::{BOOL, w},
};

fn rgb(color: u32) -> u32 {
    ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff)
}

pub(super) fn accent() -> Option<u32> {
    let c = UISettings::new()
        .ok()?
        .GetColorValue(UIColorType::Accent)
        .ok()?;
    Some((u32::from(c.R) << 16) | (u32::from(c.G) << 8) | u32::from(c.B))
}

pub fn appearance() -> Result<Appearance> {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: cbSize and uiParam describe the live, writable HIGHCONTRASTW.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            Default::default(),
        )
    }
    .map_err(win_error)?;
    let high_contrast = info.dwFlags.contains(HCF_HIGHCONTRASTON);
    // SAFETY: all four indices are public system color constants.
    let system_colors = high_contrast.then(|| unsafe {
        SystemColors {
            window: rgb(GetSysColor(COLOR_WINDOW)),
            text: rgb(GetSysColor(COLOR_WINDOWTEXT)),
            highlight: rgb(GetSysColor(COLOR_HIGHLIGHT)),
            highlight_text: rgb(GetSysColor(COLOR_HIGHLIGHTTEXT)),
        }
    });
    Ok(Appearance {
        dark: personalize(w!("AppsUseLightTheme"), 1) == 0,
        transparency: personalize(w!("EnableTransparency"), 1) == 1,
        accent_rgb: accent(),
        high_contrast,
        system_colors,
    })
}

pub fn decorate(owner: WindowHandle<'_>, dark: bool, material: Backdrop) -> Result<Backdrop> {
    let window = hwnd(owner)?;
    crate::tray::apply_window_icons(window);
    let mode = BOOL::from(dark);
    let corner = DWMWCP_ROUND;
    let requested = match material {
        Backdrop::Solid => DWMSBT_NONE,
        Backdrop::Mica => DWMSBT_MAINWINDOW,
        Backdrop::Acrylic => DWMSBT_TRANSIENTWINDOW,
    };
    let mut actual = DWMSBT_NONE;
    let size = size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32;
    // SAFETY: the owner remains borrowed throughout these synchronous calls.
    // DWM expects a 4-byte BOOL, DWM_WINDOW_CORNER_PREFERENCE and DWM_SYSTEMBACKDROP_TYPE.
    unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const mode).cast(),
            size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        if DwmSetWindowAttribute(
            window,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const requested).cast(),
            size,
        )
        .is_ok()
            && DwmGetWindowAttribute(
                window,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw mut actual).cast(),
                size,
            )
            .is_ok()
            && actual == requested
        {
            return Ok(material);
        }
        // Clear any material GPUI may previously have installed.
        let disabled = DWMSBT_NONE;
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const disabled).cast(),
            size,
        );
    }
    Ok(Backdrop::Solid)
}

#[test]
fn bgr_to_rgb() {
    assert_eq!(rgb(0x003456ab), 0xab5634);
    assert_eq!(rgb(0xff0000ff), 0xff0000);
}
#[test]
fn system_appearance() {
    let current = appearance().unwrap();
    assert_eq!(current.high_contrast, current.system_colors.is_some());
    assert!(current.accent_rgb.is_none_or(|c| c <= 0xffffff));
}
