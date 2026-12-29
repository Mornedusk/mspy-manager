//! Editing positions are UTF-8 boundaries internally. The platform uses UTF-16,
//! including a selection *relative to the replacement* during composition.
use super::super::theme::Palette;
use gpui::*;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub const MAX_CHARS: usize = 4096;

fn byte(s: &str, utf16: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        n += c.len_utf16();
        if n > utf16 {
            return i;
        }
    }
    s.len()
}
fn bytes(s: &str, r: Range<usize>) -> Range<usize> {
    byte(s, r.start)..byte(s, r.end.max(r.start))
}
fn units(s: &str, i: usize) -> usize {
    s[..s.floor_char_boundary(i)].encode_utf16().count()
}
fn utf16(s: &str, r: Range<usize>) -> Range<usize> {
    units(s, r.start)..units(s, r.end)
}
#[derive(Default)]
struct Buffer {
    text: String,
    anchor: usize,
    head: usize,
    marked: Option<Range<usize>>,
}
impl Buffer {
    fn selection(&self) -> Range<usize> {
        self.head.min(self.anchor)..self.head.max(self.anchor)
    }
    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        mark: bool,
        relative: Option<Range<usize>>,
        multiline: bool,
    ) -> bool {
        // Even CRLF uses fewer bytes per normalized character than a
        // four-byte scalar. Reject large pastes before copying the input.
        if new.len() > MAX_CHARS * 4 {
            return false;
        }
        let newline = if multiline { "\n" } else { " " };
        let clean = new.replace("\r\n", newline).replace(['\r', '\n'], newline);
        let new = clean.as_str();
        let r = range
            .map(|r| bytes(&self.text, r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        if self.text[..r.start].chars().count()
            + new.chars().count()
            + self.text[r.end..].chars().count()
            > MAX_CHARS
        {
            return false;
        }
        let i = r.start;
        self.text.replace_range(r, new);
        self.marked = (mark && !new.is_empty()).then_some(i..i + new.len());
        let sel = relative
            .map(|r| bytes(new, r))
            .unwrap_or(new.len()..new.len());
        self.anchor = i + sel.start;
        self.head = i + sel.end;
        true
    }
    fn unmark(&mut self) -> bool {
        self.marked.take().is_some()
    }
    fn step(&self, right: bool) -> usize {
        let mut indices = self.text.grapheme_indices(true).map(|(i, _)| i);
        if right {
            indices.find(|i| *i > self.head).unwrap_or(self.text.len())
        } else {
            indices.rfind(|i| *i < self.head).unwrap_or(0)
        }
    }
}

// Both GPUI position lookup methods restart at the first glyph. Advance a
// single cursor instead, keeping each line break on a grapheme boundary.
fn wrap_breaks(
    text: &str,
    glyphs: impl Iterator<Item = (usize, Pixels)>,
    width: Pixels,
    max_width: Pixels,
) -> Vec<usize> {
    let mut glyphs = glyphs.peekable();
    let mut breaks = Vec::new();
    let mut start = 0;
    let mut start_x = px(0.);
    let mut previous_x = start_x;
    for (i, grapheme) in text.grapheme_indices(true) {
        let end = i + grapheme.len();
        while glyphs.peek().is_some_and(|(index, _)| *index < end) {
            glyphs.next();
        }
        let x = glyphs.peek().map_or(width, |(_, x)| *x);
        if i > start && x - start_x > max_width {
            breaks.push(i);
            start = i;
            start_x = previous_x;
        }
        previous_x = x;
    }
    breaks
}

struct Line {
    start: usize,
    line: ShapedLine,
    origin: Point<Pixels>,
}
impl Line {
    fn end(&self) -> usize {
        self.start + self.line.text.len()
    }
    fn x(&self, i: usize) -> Pixels {
        self.origin.x
            + self
                .line
                .x_for_index(i.clamp(self.start, self.end()) - self.start)
    }
    fn bounds(&self, r: &Range<usize>) -> Bounds<Pixels> {
        let x = self.x(r.start);
        let end = self.x(r.end);
        Bounds::new(
            point(x.min(end), self.origin.y),
            size((end - x).abs().max(px(1.)), px(20.)),
        )
    }
}
pub enum Changed {
    Edited,
    TooLong,
}
pub struct Field {
    pub focus: FocusHandle,
    hint: &'static str,
    multiline: bool,
    buffer: Buffer,
    selecting: bool,
    lines: Vec<Line>,
    pub palette: Palette,
    pub locked: bool,
}
impl EventEmitter<Changed> for Field {}
impl Field {
    pub fn new(
        hint: &'static str,
        multiline: bool,
        palette: Palette,
        w: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let focus = cx.focus_handle().tab_stop(true);
            cx.on_blur(&focus, w, |field: &mut Self, w, cx| {
                field.selecting = false;
                field.unmark_text(w, cx);
            })
            .detach();
            Self {
                focus,
                hint,
                multiline,
                palette,
                buffer: Buffer::default(),
                selecting: false,
                lines: vec![],
                locked: false,
            }
        })
    }
    pub fn value(&self) -> &str {
        &self.buffer.text
    }
    pub fn composing(&self) -> bool {
        self.buffer.marked.is_some()
    }
    pub fn set(&mut self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.edit(Some(0..usize::MAX), text, false, None, w, cx);
    }
    pub fn select_all(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        self.buffer.anchor = 0;
        self.move_to(self.value().len(), true, w, cx);
    }
    fn edit(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        mark: bool,
        sel: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.buffer.replace(r, text, mark, sel, self.multiline) {
            if !mark {
                self.unmark_text(w, cx);
            }
            cx.emit(Changed::TooLong);
            return;
        }
        self.lines.clear();
        w.notify_text_input_changed(&self.focus);
        self.refresh_coordinates(w);
        cx.emit(Changed::Edited);
        cx.notify();
    }
    fn refresh_coordinates(&self, w: &Window) {
        if self.focus.is_focused(w) {
            w.invalidate_character_coordinates();
        }
    }
    fn move_to(&mut self, i: usize, extend: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.buffer.head = self.value().floor_char_boundary(i);
        if !extend {
            self.buffer.anchor = self.buffer.head
        }
        w.notify_text_selection_changed(&self.focus);
        self.refresh_coordinates(w);
        cx.notify();
    }
    fn hit(&self, p: Point<Pixels>) -> usize {
        let Some(line) = self
            .lines
            .iter()
            .rev()
            .find(|l| l.origin.y <= p.y)
            .or(self.lines.first())
        else {
            return self.buffer.head;
        };
        let index = line.start + line.line.closest_index_for_x(p.x - line.origin.x);
        self.value()
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([self.value().len()])
            .find(|i| *i >= index)
            .unwrap_or(self.value().len())
    }
    fn line(&self, index: usize) -> Option<&Line> {
        self.lines.iter().rev().find(|l| l.start <= index)
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.locked || self.composing() {
            return;
        }
        let k = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        let sel = self.buffer.selection();
        let head = self.buffer.head;
        match (m.control, k) {
            (true, "a") => self.select_all(w, cx),
            (true, "c" | "x") => {
                if !sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value()[sel].to_owned()));
                    if k == "x" {
                        self.replace_text_in_range(None, "", w, cx)
                    }
                }
            }
            (true, "v") => {
                if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.replace_text_in_range(None, &t, w, cx)
                }
            }
            (_, "left" | "right") => {
                let right = k == "right";
                let i = if !m.shift && !sel.is_empty() {
                    if right { sel.end } else { sel.start }
                } else {
                    self.buffer.step(right)
                };
                self.move_to(i, m.shift, w, cx)
            }
            (_, "home" | "end") => {
                let end = k == "end";
                let i = self
                    .line(head)
                    .filter(|_| !m.control)
                    .map(|l| if end { l.end() } else { l.start })
                    .unwrap_or(if end { self.value().len() } else { 0 });
                self.move_to(i, m.shift, w, cx)
            }
            (false, "up" | "down") if self.multiline => {
                if let Some(l) = self.line(head) {
                    let i = self.hit(point(
                        l.x(head),
                        l.origin.y + px(if k == "up" { -20. } else { 20. }),
                    ));
                    self.move_to(i, m.shift, w, cx);
                }
            }
            (false, "backspace" | "delete") => {
                if sel.is_empty() {
                    self.buffer.anchor = self.buffer.step(k == "delete")
                }
                self.replace_text_in_range(None, "", w, cx)
            }
            (false, "enter") if self.multiline => self.replace_text_in_range(None, "\n", w, cx),
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }
    fn layout(&self, b: Bounds<Pixels>, w: &mut Window) -> Vec<Line> {
        let style = w.text_style();
        let empty = self.value().is_empty();
        let text = if empty { self.hint } else { self.value() };
        let selected = self.buffer.selection();
        let shape = |t: &str, offset: usize| {
            let run = TextRun {
                len: t.len(),
                font: style.font(),
                color: if empty {
                    self.palette.muted
                } else {
                    self.palette.text
                },
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let start = selected.start.saturating_sub(offset).min(t.len());
            let end = selected.end.saturating_sub(offset).min(t.len());
            if self.palette.hc && self.focus.is_focused(w) && start < end {
                let runs = [
                    TextRun {
                        len: start,
                        ..run.clone()
                    },
                    TextRun {
                        len: end - start,
                        color: self.palette.on_accent,
                        ..run.clone()
                    },
                    TextRun {
                        len: t.len() - end,
                        ..run
                    },
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect::<Vec<_>>();
                w.text_system()
                    .shape_line(t.to_owned().into(), px(14.), &runs, None)
            } else {
                w.text_system()
                    .shape_line(t.to_owned().into(), px(14.), &[run], None)
            }
        };
        let mut lines = Vec::new();
        let mut base = 0;
        for paragraph in text.split('\n') {
            let full = shape(paragraph, base);
            let mut start = 0;
            if self.multiline && full.width > b.size.width {
                let glyphs = full
                    .runs
                    .iter()
                    .flat_map(|r| &r.glyphs)
                    .map(|g| (g.index, g.position.x));
                for end in wrap_breaks(paragraph, glyphs, full.width, b.size.width - px(2.)) {
                    lines.push(Line {
                        start: base + start,
                        line: shape(&paragraph[start..end], base + start),
                        origin: b.origin,
                    });
                    start = end;
                }
            }
            lines.push(Line {
                start: base + start,
                line: if start == 0 {
                    full
                } else {
                    shape(&paragraph[start..], base + start)
                },
                origin: b.origin,
            });
            base += paragraph.len() + 1;
        }
        let i = lines
            .iter()
            .rposition(|l| l.start <= self.buffer.head)
            .unwrap_or(0);
        let dx = (lines[i].x(self.buffer.head) + px(2.) - b.right()).max(px(0.));
        let dy = (px(20. * (i + 1) as f32) - b.size.height).max(px(0.));
        for (j, l) in lines.iter_mut().enumerate() {
            l.origin.x -= dx;
            l.origin.y += px(j as f32 * 20.) - dy;
        }
        lines
    }
    fn paint(&self, w: &mut Window, cx: &mut App) {
        let p = self.palette;
        let sel = self.buffer.selection();
        let active = self.focus.is_focused(w);
        for l in &self.lines {
            if active && sel.start < l.end() && sel.end > l.start {
                w.paint_quad(fill(
                    l.bounds(&sel),
                    if p.hc {
                        p.accent
                    } else {
                        p.accent.opacity(0.25)
                    },
                ));
            }
            let _ = l
                .line
                .paint(l.origin, px(20.), TextAlign::Left, None, w, cx);
            if let Some(r) = &self.buffer.marked
                && r.start < l.end()
                && r.end > l.start
            {
                let mut b = l.bounds(r);
                b.origin.y += px(19.);
                b.size.height = px(1.);
                w.paint_quad(fill(b, p.accent));
            }
        }
        if active
            && sel.is_empty()
            && let Some(l) = self.line(sel.start)
        {
            w.paint_quad(fill(l.bounds(&sel), p.text))
        }
    }
}
impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = bytes(self.value(), r);
        *actual = Some(utf16(self.value(), r.clone()));
        Some(self.value()[r].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: utf16(self.value(), self.buffer.selection()),
            reversed: self.buffer.head < self.buffer.anchor,
        })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let r = bytes(self.value(), r);
        self.buffer.anchor = r.start;
        self.move_to(r.end, true, w, cx);
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.value().encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.buffer.marked.clone().map(|r| utf16(self.value(), r))
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.buffer.unmark() {
            w.notify_text_input_changed(&self.focus);
            self.refresh_coordinates(w);
            cx.emit(Changed::Edited);
            cx.notify();
        }
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.locked {
            self.edit(r, text, false, None, w, cx)
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.locked {
            self.edit(r, text, true, sel, w, cx)
        }
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.lines.is_empty() {
            self.lines = self.layout(b, w)
        }
        let r = bytes(self.value(), r);
        Some(self.line(r.start)?.bounds(&r))
    }
    fn selection_bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        if r.is_empty() {
            return self.bounds_for_range(r, b, w, cx).into_iter().collect();
        }
        if self.lines.is_empty() {
            self.lines = self.layout(b, w)
        }
        let r = bytes(self.value(), r);
        self.lines
            .iter()
            .filter(|l| l.start < r.end && l.end() > r.start)
            .map(|l| l.bounds(&r))
            .collect()
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(units(self.value(), self.hit(p)))
    }
}
impl Render for Field {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // GPUI omits focus paths from blur events for inactive windows.
        if self.composing() && !self.focus.is_focused(w) {
            self.unmark_text(w, cx);
        }
        let p = self.palette;
        let a = cx.entity();
        let input = a.clone();
        div()
            .id("field")
            .w_full()
            .min_w_0()
            .h(px(if self.multiline { 92. } else { 32. }))
            .flex_shrink_0()
            .role(if self.multiline {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            })
            .aria_label(self.hint)
            .aria_value(self.value().to_owned())
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .rounded(px(4.))
            .bg(p.card)
            .border_1()
            .border_color(p.divider)
            .relative()
            .focus(move |s| s.border_color(p.accent).bg(p.flyout))
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(p.muted)
                    .in_focus(move |s| s.h(px(2.)).bg(p.accent)),
            )
            .px(px(9.))
            .pt(px(5.))
            .pb(px(5.))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    s.focus.focus(w, cx);
                    if s.composing() {
                        return;
                    }
                    s.selecting = true;
                    if e.click_count >= 2 {
                        s.select_all(w, cx)
                    } else {
                        s.move_to(s.hit(e.position), e.modifiers.shift, w, cx)
                    }
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| {
                if s.selecting && e.dragging() {
                    s.move_to(s.hit(e.position), true, w, cx)
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.selecting = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.selecting = false),
            )
            .child(
                div().size_full().overflow_hidden().child(
                    canvas(
                        move |b, w, cx| a.read(cx).layout(b, w),
                        move |b, lines, w, cx| {
                            input.update(cx, |f, _| f.lines = lines);
                            let f = input.read(cx);
                            let handle = f.focus.clone();
                            if !f.locked {
                                w.handle_input(
                                    &handle,
                                    ElementInputHandler::new(b, input.clone()),
                                    cx,
                                )
                            }
                            input.update(cx, |f, cx| f.paint(w, cx));
                        },
                    )
                    .size_full(),
                ),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn range_clamps_surrogates_and_eof() {
        let s = "头🚀a尾";
        assert_eq!(bytes(s, 2..3), 3..7);
        assert_eq!(utf16(s, 3..7), 1..3);
        assert_eq!(byte(s, usize::MAX), s.len());
        for (i, _) in s.char_indices() {
            assert_eq!(byte(s, units(s, i)), i)
        }
    }
    #[::core::prelude::v1::test]
    fn composition_replaces_only_mark_and_uses_relative_caret() {
        let mut b = Buffer::default();
        b.replace(None, "📚书尾", false, None, false);
        b.replace(Some(2..3), "pin", true, Some(1..1), false);
        assert_eq!(b.head, 5);
        b.replace(None, "拼音", true, Some(1..2), false);
        assert_eq!(b.selection(), 7..10);
        b.replace(None, "拼", false, None, false);
        assert_eq!(b.text, "📚拼尾");
        assert!(b.marked.is_none());
    }
    #[::core::prelude::v1::test]
    fn graphemes_are_atomic() {
        let mut b = Buffer::default();
        b.replace(None, "字👩‍💻e\u{301}", false, None, false);
        b.head = b.step(false);
        assert_eq!(b.step(false), 3);
        assert_eq!(b.step(true), b.text.len());
    }
    #[::core::prelude::v1::test]
    fn blur_ends_composition_without_losing_text_or_selection() {
        let mut b = Buffer::default();
        b.replace(None, "拼音", true, Some(1..1), false);
        assert!(b.unmark());
        assert!(b.marked.is_none());
        assert_eq!(b.selection(), 3..3);
        b.replace(None, "字", false, None, false);
        assert_eq!(b.text, "拼字音");
    }
    #[::core::prelude::v1::test]
    fn budget_counts_scalars_after_normalization_and_replacement() {
        let mut b = Buffer::default();
        let full = "🚀".repeat(4096);
        assert!(b.replace(None, &full, false, None, true));
        assert!(!b.replace(None, "字", false, None, true));
        b.anchor = full.len() - 4;
        assert!(!b.replace(None, &"x".repeat(1_000_000), false, None, true));
        assert_eq!(b.text, full);
        assert_eq!(b.selection(), full.len() - 4..full.len());
        assert!(b.replace(None, "\r\n", true, None, true));
        assert!(b.text.ends_with('\n'));
        assert!(b.replace(None, "字", false, None, true));
        assert_eq!(b.text.chars().count(), 4096);
    }
    #[::core::prelude::v1::test]
    fn long_paragraph_wrap_traverses_glyphs_once() {
        let text = "中".repeat(4096);
        let mut visited = 0;
        let glyphs = text.char_indices().enumerate().map(|(i, (index, _))| {
            visited += 1;
            (index, px(i as f32))
        });
        let breaks = wrap_breaks(&text, glyphs, px(4096.), px(8.));
        assert_eq!(visited, 4096);
        assert_eq!(breaks, (24..text.len()).step_by(24).collect::<Vec<_>>());
    }
    #[::core::prelude::v1::test]
    fn narrow_wrap_never_splits_graphemes_or_stalls() {
        let text = "👩‍💻e\u{301}中";
        let glyphs = text
            .char_indices()
            .enumerate()
            .map(|(i, (index, _))| (index, px(i as f32)));
        assert_eq!(
            wrap_breaks(text, glyphs, px(6.), px(0.)),
            vec!["👩‍💻".len(), "👩‍💻e\u{301}".len()]
        );
    }
}
