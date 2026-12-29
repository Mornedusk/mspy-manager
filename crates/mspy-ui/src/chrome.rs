use crate::{components::controls::row, theme::Palette};
use gpui::{prelude::*, *};
use mspy_win::Backdrop;
use raw_window_handle::HasWindowHandle;

pub fn options(quick: bool, cx: &App) -> WindowOptions {
    let dimensions = if quick {
        size(px(420.), px(252.))
    } else {
        size(px(1040.), px(720.))
    };
    let display = cx.active_display().map(|d| d.id());
    let bounds = Bounds::centered(display, dimensions, cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display,
        window_min_size: Some(if quick {
            dimensions
        } else {
            size(px(760.), px(500.))
        }),
        titlebar: Some(TitlebarOptions {
            title: Some(
                if quick {
                    "快速添加"
                } else {
                    "微软拼音词库管理器"
                }
                .into(),
            ),
            appears_transparent: true,
            ..Default::default()
        }),
        kind: if quick {
            WindowKind::PopUp
        } else {
            WindowKind::Normal
        },
        is_resizable: !quick,
        is_minimizable: !quick,
        window_background: if quick {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::MicaBackdrop
        },
        ..Default::default()
    }
}
pub fn decorate(window: &Window, dark: bool, material: Backdrop) -> bool {
    use WindowBackgroundAppearance::*;
    window.set_background_appearance(match material {
        Backdrop::Mica => MicaBackdrop,
        Backdrop::Acrylic => Transparent,
        Backdrop::Solid => Opaque,
    });
    let actual = HasWindowHandle::window_handle(window)
        .ok()
        .and_then(|h| mspy_win::decorate(h, dark, material).ok())
        .unwrap_or(Backdrop::Solid);
    if actual == Backdrop::Solid {
        window.set_background_appearance(Opaque)
    }
    actual != Backdrop::Solid
}
pub fn font_stack() -> Font {
    let mut f = font("Segoe UI Variable");
    f.fallbacks = Some(FontFallbacks::from_fonts(vec![
        "Segoe UI".into(),
        "Microsoft YaHei UI".into(),
    ]));
    f
}
pub fn titlebar(p: Palette, dirty: bool, quick: bool, max: bool) -> Div {
    use WindowControlArea::*;
    let title = if quick {
        "快速添加"
    } else {
        "微软拼音词库管理器"
    };
    let control = move |id: &'static str, icon: &'static str, area: WindowControlArea| {
        row()
            .id(id)
            .role(Role::Button)
            .aria_label(id)
            .justify_center()
            .h_full()
            .w(px(46.))
            .font_family("Segoe Fluent Icons")
            .text_size(px(12.))
            .window_control_area(area)
            .hover(move |s| {
                if matches!(area, Close) && !p.hc {
                    s.bg(rgb(0xc42b1c)).text_color(white())
                } else {
                    s.bg(p.hover)
                }
            })
            .child(icon)
    };
    row()
        .w_full()
        .h(px(40.))
        .flex_shrink_0()
        .child(
            row()
                .h_full()
                .flex_1()
                .gap(px(10.))
                .pl(px(16.))
                .window_control_area(Drag)
                .child(
                    row()
                        .justify_center()
                        .size(px(22.))
                        .rounded(px(5.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .bg(p.accent)
                        .text_color(p.on_accent)
                        .child("拼"),
                )
                .child(div().text_size(px(12.)).child(title))
                .when(dirty, |e| {
                    e.child(div().rounded_full().size(px(6.)).bg(p.accent))
                }),
        )
        .when(!quick, |e| {
            e.child(control("最小化", "\u{e921}", Min)).child(control(
                if max { "还原" } else { "最大化" },
                if max { "\u{e923}" } else { "\u{e922}" },
                Max,
            ))
        })
        .child(control("关闭", "\u{e8bb}", Close))
}
