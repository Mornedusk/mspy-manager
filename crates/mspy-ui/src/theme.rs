use gpui::{Hsla, rgb, rgba};
use mspy_core::{Settings, Theme};
use mspy_win::{Appearance, Backdrop};

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub hc: bool,
    pub solid: Hsla,
    pub tint: Hsla,
    pub surface: Hsla,
    pub card: Hsla,
    pub flyout: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub stroke: Hsla,
    pub divider: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub disabled: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub selected: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub error: Hsla,
}

fn luminance(c: u32) -> f32 {
    let channel = |shift: u32| {
        let x = ((c >> shift) & 255) as f32 / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    channel(16) * 0.2126 + channel(8) * 0.7152 + channel(0) * 0.0722
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn accent(system: Option<u32>, dark: bool) -> (u32, u32) {
    let base = if dark { 0x2c2c2c } else { 0xf3f3f3 };
    let color = system
        .filter(|c| *c <= 0xffffff && contrast(*c, base) >= 4.5)
        .unwrap_or(if dark { 0x60cdff } else { 0x005fb8 });
    (
        color,
        if contrast(color, 0) > contrast(color, 0xffffff) {
            0
        } else {
            0xffffff
        },
    )
}

pub fn material(settings: &Settings, a: Appearance, quick: bool) -> Backdrop {
    if quick || a.high_contrast || !a.transparency || !settings.backdrop {
        Backdrop::Solid
    } else {
        Backdrop::Mica
    }
}

pub fn palette(settings: &Settings, a: Appearance) -> Palette {
    let dark = match settings.theme {
        Theme::System => a.dark,
        Theme::Dark => true,
        Theme::Light => false,
    };
    let pick = |l, d| if dark { d } else { l };
    let c = |l, d| Hsla::from(rgb(pick(l, d)));
    let layer = |l, d| Hsla::from(rgba(pick(l, d)));
    let (accent, fg) = accent(a.accent_rgb, dark);
    let mut p = Palette {
        dark,
        hc: a.high_contrast,
        solid: c(0xf3f3f3, 0x202020),
        tint: layer(0xffffff26, 0x20202033),
        surface: layer(0xffffff80, 0xffffff0d),
        card: layer(0xffffffb3, 0xffffff0f),
        flyout: c(0xfcfcfc, 0x2c2c2c),
        hover: layer(0x00000009, 0xffffff15),
        pressed: layer(0x00000010, 0xffffff1f),
        stroke: layer(0x0000000f, 0xffffff12),
        divider: layer(0x00000014, 0xffffff17),
        text: c(0x1a1a1a, 0xffffff),
        muted: c(0x5c5c5c, 0xc8c8c8),
        disabled: c(0x949494, 0x868686),
        accent: rgb(accent).into(),
        on_accent: rgb(fg).into(),
        selected: rgba((accent << 8) | pick(0x1a, 0x24)).into(),
        success: c(0x0f6c38, 0x6ccb5f),
        warning: c(0x8a4b08, 0xfce100),
        error: c(0xb10e1c, 0xff99a4),
    };
    if a.high_contrast {
        let s = a.system_colors.unwrap_or(mspy_win::SystemColors {
            window: 0,
            text: 0xffffff,
            highlight: 0xffff00,
            highlight_text: 0,
        });
        let bg = rgb(s.window).into();
        let fg = rgb(s.text).into();
        let hi = rgb(s.highlight).into();
        p = Palette {
            dark: luminance(s.window) < 0.5,
            hc: true,
            solid: bg,
            tint: bg,
            surface: bg,
            card: bg,
            flyout: bg,
            hover: bg,
            pressed: bg,
            stroke: fg,
            divider: fg,
            text: fg,
            muted: fg,
            disabled: fg,
            accent: hi,
            on_accent: rgb(s.highlight_text).into(),
            selected: bg,
            success: fg,
            warning: fg,
            error: fg,
        };
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_accent_is_legible() {
        assert_eq!(accent(Some(0xfffffa), false), (0x005fb8, 0xffffff));
        assert_eq!(accent(Some(0x333333), true), (0x60cdff, 0));
        for dark in [false, true] {
            for value in [0, 0xff22cc, 0x224477, 0x777777, 0xffffff] {
                let (bg, fg) = accent(Some(value), dark);
                assert!(contrast(bg, fg) >= 4.5);
                assert!(contrast(bg, if dark { 0x2c2c2c } else { 0xf3f3f3 }) >= 4.5);
            }
        }
    }
    #[test]
    fn only_main_window_uses_mica() {
        let settings = Settings::default();
        for dark in [false, true] {
            let a = Appearance {
                dark,
                high_contrast: false,
                transparency: true,
                accent_rgb: None,
                system_colors: None,
            };
            assert_eq!(material(&settings, a, true), Backdrop::Solid);
            assert_eq!(material(&settings, a, false), Backdrop::Mica);
            assert_eq!(palette(&settings, a).flyout.a, 1.);
        }
    }
    #[test]
    fn contrast_mode_always_wins() {
        let a = Appearance {
            dark: false,
            high_contrast: true,
            transparency: true,
            accent_rgb: None,
            system_colors: None,
        };
        let settings = Settings::default();
        assert_eq!(material(&settings, a, true), Backdrop::Solid);
        assert_eq!(material(&settings, a, false), Backdrop::Solid);
        let p = palette(&settings, a);
        assert!(p.dark && p.hc && p.solid == p.card);
    }
}
