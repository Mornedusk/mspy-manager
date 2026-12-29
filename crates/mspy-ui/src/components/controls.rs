use crate::theme::Palette;
use gpui::{prelude::*, *};

pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col()
}
pub fn grow() -> Div {
    div().flex_1().min_w_0()
}
pub fn card(p: Palette) -> Div {
    col()
        .gap(px(12.))
        .p(px(16.))
        .rounded(px(8.))
        .bg(p.card)
        .border_1()
        .border_color(p.stroke)
        .flex_shrink_0()
}
pub fn heading(label: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(20.))
        .line_height(px(28.))
        .child(label.into())
}
pub fn caption(p: Palette, s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(p.muted)
        .child(s.into())
}
pub fn icon(code: &'static str) -> Div {
    div()
        .font_family("Segoe Fluent Icons")
        .text_size(px(16.))
        .child(code)
}
pub fn badge(p: Palette, color: Hsla, label: impl Into<SharedString>) -> Div {
    row()
        .gap(px(5.))
        .px(px(8.))
        .h(px(22.))
        .rounded_full()
        .flex_shrink_0()
        .bg(if p.hc { p.solid } else { color.opacity(0.11) })
        .text_color(color)
        .text_size(px(12.))
        .child(div().size(px(5.)).rounded_full().bg(color))
        .child(label.into())
}
pub fn info(p: Palette, label: impl Into<SharedString>, warning: bool) -> Div {
    row()
        .gap(px(10.))
        .px(px(12.))
        .py(px(8.))
        .rounded(px(6.))
        .bg(p.card)
        .border_1()
        .border_color(p.stroke)
        .child(
            icon(if warning { "\u{e7ba}" } else { "\u{e946}" }).text_color(if warning {
                p.warning
            } else {
                p.success
            }),
        )
        .child(
            grow()
                .text_size(px(13.))
                .line_height(px(18.))
                .child(label.into()),
        )
}
pub fn modal(p: Palette, title: &'static str) -> Stateful<Div> {
    col()
        .id("modal")
        .role(Role::Dialog)
        .aria_label(title)
        .w(px(512.))
        .max_w(relative(0.94))
        .max_h(relative(0.90))
        .gap(px(16.))
        .p(px(24.))
        .shadow_xl()
        .rounded(px(8.))
        .bg(p.flyout)
        .border_1()
        .border_color(p.stroke)
        .child(heading(title))
}
pub fn drawer(p: Palette) -> Stateful<Div> {
    col()
        .id("drawer")
        .role(Role::Dialog)
        .aria_label("短语编辑器")
        .w(px(360.))
        .h_full()
        .p(px(24.))
        .gap(px(16.))
        .bg(p.flyout)
        .border_l_1()
        .border_color(p.stroke)
        .shadow_xl()
        .overflow_y_scroll()
}
pub fn scrim(p: Palette, side: bool) -> Div {
    row()
        .absolute()
        .inset_0()
        .occlude()
        .bg(if p.hc {
            p.solid
        } else {
            rgba(0x00000040).into()
        })
        .when(side, |e| e.justify_end())
        .when(!side, |e| e.justify_center())
}

#[derive(Clone, Copy, PartialEq)]
pub enum StyleKind {
    Primary,
    Standard,
    Ghost,
    Danger,
}
pub use StyleKind::*;
pub fn button(
    p: Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    style: StyleKind,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let label = label.into();
    let primary = style == Primary && enabled;
    let fg = if !enabled {
        p.disabled
    } else if primary {
        p.on_accent
    } else if style == Danger {
        p.error
    } else {
        p.text
    };
    let bg = if primary {
        p.accent
    } else if style == Ghost {
        transparent_black()
    } else {
        p.card
    };
    row()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .gap(px(6.))
        .justify_center()
        .flex_shrink_0()
        .h(px(32.))
        .px(px(12.))
        .whitespace_nowrap()
        .rounded(px(4.))
        .border_1()
        .border_color(if style == Ghost && !p.hc {
            transparent_black()
        } else {
            p.stroke
        })
        .bg(bg)
        .text_color(fg)
        .when(enabled, |b| {
            b.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| {
                    s.border_2()
                        .border_color(if primary { p.on_accent } else { p.accent })
                })
                .hover(move |s| {
                    if primary {
                        s.bg(p.accent.opacity(0.91))
                    } else {
                        s.bg(p.hover)
                    }
                })
                .active(move |s| {
                    if primary {
                        s.bg(p.accent.opacity(0.80))
                    } else {
                        s.bg(p.pressed)
                    }
                })
                .on_click(move |e, w, cx| {
                    cx.stop_propagation();
                    on_click(e, w, cx)
                })
        })
        .child(label)
}
pub fn toggle(
    p: Palette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    enabled: bool,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::Switch)
        .aria_label(label.into())
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .h(px(32.))
        .rounded(px(6.))
        .px(px(3.))
        .flex_shrink_0()
        .when(enabled, |b| {
            b.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.border_2().border_color(p.accent))
                .on_click(click)
        })
        .when(!enabled, |b| b.opacity(0.55))
        .child(
            row()
                .w(px(40.))
                .h(px(20.))
                .rounded_full()
                .border_1()
                .border_color(if on { p.accent } else { p.muted })
                .px(px(3.))
                .when(on, |b| b.bg(p.accent).justify_end())
                .child(div().size(px(12.)).rounded_full().bg(if on {
                    p.on_accent
                } else {
                    p.muted
                })),
        )
}
pub fn segments<const N: usize>(
    p: Palette,
    id: &'static str,
    options: [&'static str; N],
    index: usize,
    enabled: bool,
    change: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let change = std::rc::Rc::new(change);
    row()
        .id(id)
        .gap(px(2.))
        .rounded(px(5.))
        .bg(p.hover)
        .children(options.into_iter().enumerate().map(|(i, item)| {
            let cb = change.clone();
            button(
                p,
                i,
                item,
                if i == index { Standard } else { Ghost },
                enabled,
                move |_, w, cx| cb(i, w, cx),
            )
            .role(Role::Tab)
            .aria_selected(i == index)
            .when(i == index, |b| b.border_1().border_color(p.accent))
        }))
}

pub struct Tip(pub &'static str, pub Palette);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .py(px(5.))
            .px(px(9.))
            .rounded(px(5.))
            .bg(self.1.flyout)
            .text_color(self.1.text)
            .shadow_md()
            .child(self.0)
    }
}
