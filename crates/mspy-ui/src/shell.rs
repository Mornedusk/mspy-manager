use crate::{
    chrome,
    components::{
        controls::*,
        field::{Changed, Field, MAX_CHARS},
    },
    driver::{Driver, Finished, Search, Source},
    theme::{self, Palette},
};
use gpui::{prelude::*, *};
use mspy_core::{
    Command, ConflictPolicy, Format, ImportRequest, PackId, Phrase, RowId, Settings, Slot,
    SnapshotId, Target, Theme, ViewData,
};
use mspy_win::{Backdrop, Dialog, Launch};
use std::{path::PathBuf, sync::Arc};

#[path = "views/candidates.rs"]
mod candidates;
#[path = "views/import.rs"]
mod import;
#[path = "views/packs.rs"]
mod packs;
#[path = "views/phrases.rs"]
mod phrases;
#[path = "views/quick_add.rs"]
mod quick_add;
#[path = "views/settings.rs"]
mod settings;
#[path = "views/snapshots.rs"]
mod snapshots;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Phrases,
    Packs,
    Candidates,
    Snapshots,
    Settings,
}
const PAGES: [(Page, &str, &str); 5] = [
    (Page::Phrases, "自定义短语", "\u{e8d2}"),
    (Page::Packs, "词库包", "\u{e8f1}"),
    (Page::Candidates, "候选词", "\u{e8ef}"),
    (Page::Snapshots, "时光机快照", "\u{e81c}"),
    (Page::Settings, "设置", "\u{e713}"),
];
#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    Discard,
    Close,
    Quit,
    DropDraft,
    NewDraft,
    Delete(RowId),
    Uninstall(PackId),
    Clear,
    Restore(SnapshotId),
}
enum Panel {
    Export,
    Name(PathBuf),
    Review,
    Confirm(Confirm),
}
struct Draft {
    id: Option<RowId>,
    original: Phrase,
}

const QUERY: usize = 0;
const TEXT: usize = 1;
const CODE: usize = 2;
const NAME: usize = 3;
const LABEL: usize = 4;
const RANK: usize = 5;
const FIELDS: [&str; 6] = [
    "搜索  ·  Ctrl+K",
    "短语内容",
    "输入码",
    "词库名称",
    "快照名称",
    "候选位",
];

pub struct Shell {
    driver: Entity<Driver>,
    quick: bool,
    page: Page,
    p: Palette,
    requested: Backdrop,
    material: bool,
    fields: [Entity<Field>; 6],
    root: FocusHandle,
    overlay: FocusHandle,
    restore: Option<FocusHandle>,
    pub search: Search,
    scroll: UniformListScrollHandle,
    revision: Option<u64>,
    selected: Option<usize>,
    selected_id: Option<RowId>,
    conflicts: bool,
    slot: Slot,
    draft: Option<Draft>,
    panel: Option<Panel>,
    restore_consent: bool,
    picking: bool,
    rank: u16,
    policy: ConflictPolicy,
    ambiguous: bool,
    import_file: Option<PathBuf>,
    error: Option<String>,
    apply_after: bool,
}
fn writable(v: &ViewData, slot: Slot) -> bool {
    v.capabilities.get(&slot).is_some_and(|c| c.writable)
}
fn reason(v: &ViewData, slot: Slot) -> String {
    v.capabilities
        .get(&slot)
        .and_then(|c| c.reason.clone())
        .unwrap_or_else(|| "未检测到可安全写入的格式".into())
}
fn slot_name(slot: Slot) -> &'static str {
    match slot {
        Slot::Udp => "自定义短语",
        Slot::Udl => "用户词库",
        Slot::Pinned => "置顶词",
        Slot::Deleted => "屏蔽词",
        Slot::History => "输入历史",
    }
}
fn byte_size(bytes: u64) -> String {
    if bytes >= 1048576 {
        format!("{:.2} MB", bytes as f64 / 1048576.)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.)
    } else {
        format!("{bytes} B")
    }
}
fn field(e: &Entity<Field>) -> Div {
    grow().child(e.clone())
}
fn list_row(p: Palette, i: usize, selected: bool) -> Stateful<Div> {
    row()
        .id(("item", i))
        .role(Role::ListItem)
        .aria_selected(selected)
        .w_full()
        .h(px(40.))
        .gap(px(12.))
        .px(px(12.))
        .border_b_1()
        .border_color(p.stroke)
        .when(selected, |r| {
            r.bg(p.selected).border_l_2().border_color(p.accent)
        })
        .when(!selected, |r| r.hover(move |r| r.bg(p.hover)))
}
fn page_body() -> Div {
    col().size_full().min_h_0().gap(px(12.))
}
fn toolbar() -> Div {
    row().gap(px(8.)).w_full().flex_shrink_0()
}
impl Shell {
    pub fn new(
        driver: Entity<Driver>,
        quick: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let d = driver.read(cx);
        let settings = d.settings();
        let p = theme::palette(&settings, d.appearance);
        let requested = theme::material(&settings, d.appearance, quick);
        let material = chrome::decorate(w, p.dark, requested);
        let fields = std::array::from_fn(|i| Field::new(FIELDS[i], i == TEXT && !quick, p, w, cx));
        let mut shell = Self {
            driver: driver.clone(),
            quick,
            page: Page::Phrases,
            p,
            requested,
            material,
            fields,
            root: cx.focus_handle(),
            overlay: cx.focus_handle(),
            restore: None,
            search: Search::default(),
            scroll: UniformListScrollHandle::new(),
            revision: None,
            selected: None,
            selected_id: None,
            conflicts: false,
            slot: Slot::Pinned,
            draft: None,
            panel: None,
            restore_consent: false,
            picking: false,
            rank: 1,
            policy: ConflictPolicy::KeepExisting,
            ambiguous: false,
            import_file: None,
            error: None,
            apply_after: false,
        };
        for (i, f) in shell.fields.iter().enumerate() {
            cx.subscribe_in(f, w, move |s, f, change: &Changed, _, cx| {
                if matches!(change, Changed::TooLong) {
                    let message = format!("输入内容超过 {MAX_CHARS} 个字符，未更改原有内容。");
                    if s.quick || s.panel.is_some() || s.draft.is_some() {
                        s.error = Some(message);
                    } else {
                        s.driver.update(cx, |d, cx| {
                            d.banner = Some((message, true));
                            cx.notify();
                        });
                    }
                    cx.notify();
                    return;
                }
                if i == QUERY && !f.read(cx).composing() {
                    s.filter(cx)
                }
                if i != QUERY {
                    s.error = None
                }
                cx.notify();
            })
            .detach()
        }
        cx.subscribe_in(&driver, w, |s, _, event: &Finished, w, cx| {
            s.finished(event, w, cx)
        })
        .detach();
        cx.observe_in(&driver, w, |s, _, w, cx| s.sync(w, cx))
            .detach();
        cx.observe_window_appearance(w, |s, _, cx| {
            s.driver.update(cx, |d, cx| d.refresh_appearance(cx))
        })
        .detach();
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |s, cx| s.can_close(w, cx)).unwrap_or(true)
        });
        if quick {
            let rank = shell.fields[RANK].read(cx).focus.clone();
            cx.on_focus(&rank, w, |s, w, cx| {
                s.fields[RANK].update(cx, |f, cx| f.select_all(w, cx))
            })
            .detach();
            shell.set(RANK, "1", w, cx);
            shell.focus(TEXT, w, cx)
        } else {
            shell.root.focus(w, cx)
        }
        shell.sync(w, cx);
        shell
    }
    pub fn activated(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.driver.read(cx).quit_requested && !self.busy(cx) {
            if self.draft_dirty(cx)
                || self.driver.read(cx).dirty() > 0
                || (self.quick
                    && (self.driver.read(cx).both_open()
                        || !self.value(TEXT, cx).is_empty()
                        || !self.value(CODE, cx).is_empty()))
            {
                self.present(Panel::Confirm(Confirm::Quit), w, cx)
            } else {
                cx.quit()
            }
        } else if self.quick {
            self.focus(TEXT, w, cx)
        }
    }
    fn busy(&self, cx: &App) -> bool {
        self.driver.read(cx).busy()
    }
    fn data(&self, cx: &App) -> Option<Arc<ViewData>> {
        self.driver.read(cx).view.clone()
    }
    fn value<'a>(&self, i: usize, cx: &'a App) -> &'a str {
        self.fields[i].read(cx).value()
    }
    fn focus(&self, i: usize, w: &mut Window, cx: &mut App) {
        self.fields[i].read(cx).focus.clone().focus(w, cx)
    }
    fn set(&self, i: usize, t: &str, w: &mut Window, cx: &mut App) {
        self.fields[i].update(cx, |f, cx| f.set(t, w, cx))
    }
    fn sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let d = self.driver.read(cx);
        let s = d.settings();
        let p = theme::palette(&s, d.appearance);
        let requested = theme::material(&s, d.appearance, self.quick);
        let rev = d.view.as_ref().map(|v| v.revision);
        let lock = d.busy();
        if self.p != p || self.requested != requested {
            self.material = chrome::decorate(w, p.dark, requested);
            self.p = p;
            self.requested = requested;
        }
        for (i, field) in self.fields.iter().enumerate() {
            let locked = lock && i != QUERY;
            if field.read(cx).palette != p || field.read(cx).locked != locked {
                field.update(cx, |f, cx| {
                    f.palette = p;
                    f.locked = locked;
                    if locked {
                        f.unmark_text(w, cx);
                    }
                    cx.notify()
                })
            }
        }
        if self.revision != rev {
            self.filter(cx)
        }
        cx.notify()
    }
    fn submit(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        self.error = None;
        self.driver.update(cx, |d, cx| d.submit(command, cx))
    }
    fn finished(&mut self, e: &Finished, w: &mut Window, cx: &mut Context<Self>) {
        if !e.success {
            self.apply_after = false;
            if self.quick == matches!(e.command, Command::QuickAdd(_))
                || matches!(e.command, Command::Load)
            {
                self.error = self.driver.read(cx).banner.as_ref().map(|b| b.0.clone());
            }
            if matches!(self.panel, Some(Panel::Review)) && self.driver.read(cx).preview.is_none() {
                self.dismiss(w, cx)
            }
            cx.notify();
            return;
        }
        if self.quick {
            if matches!(e.command, Command::QuickAdd(_)) {
                w.remove_window()
            }
            return;
        }
        match &e.command {
            Command::PutPhrase { .. } | Command::DeletePhrases(_) => {
                self.draft = None;
                self.dismiss(w, cx);
                if std::mem::take(&mut self.apply_after) && self.driver.read(cx).dirty() > 0 {
                    self.submit(Command::Apply, cx);
                }
            }
            Command::BrowsePack(_) => {
                self.navigate(Page::Packs, w, cx);
                self.focus(QUERY, w, cx)
            }
            Command::PreviewImport(_) => {
                self.policy = ConflictPolicy::KeepExisting;
                self.ambiguous = false;
                self.present(Panel::Review, w, cx)
            }
            Command::TakeSnapshot(_) => self.set(LABEL, "", w, cx),
            Command::Discard if matches!(self.panel, Some(Panel::Confirm(Confirm::Close))) => {
                self.driver.update(cx, |d, _| d.words = None);
                w.remove_window()
            }
            Command::AcceptImport { .. }
            | Command::CancelImport(_)
            | Command::ExportPhrases { .. }
            | Command::ClearHistory
            | Command::Restore(_)
            | Command::UninstallPack(_) => self.dismiss(w, cx),
            Command::Discard if self.driver.read(cx).words.is_none() => self.dismiss(w, cx),
            Command::Load if self.driver.read(cx).words.is_some() => self.back(w, cx),
            Command::Apply | Command::Discard
                if self.page == Page::Packs && self.driver.read(cx).words.is_some() =>
            {
                self.dismiss(w, cx);
                self.back(w, cx)
            }
            _ => {}
        }
        cx.notify()
    }
    fn navigate(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        if page != Page::Packs {
            self.driver.update(cx, |d, _| d.words = None)
        }
        self.page = page;
        self.error = None;
        self.selected_id = None;
        self.root.focus(w, cx);
        if self.value(QUERY, cx).is_empty() {
            self.filter(cx)
        } else {
            self.set(QUERY, "", w, cx)
        }
        cx.notify();
    }
    fn filter(&mut self, cx: &mut Context<Self>) {
        let data = self.data(cx);
        let revision = data.as_ref().map(|v| v.revision);
        if self.revision != revision {
            self.revision = revision;
            self.selected_id = None;
            self.restore_consent = false;
        }
        if self.quick {
            return;
        }
        self.selected = None;
        let Some(v) = data else { return };
        self.scroll = UniformListScrollHandle::new();
        let source = match self.page {
            Page::Phrases => Source::Phrases(v.phrases.clone(), self.conflicts),
            Page::Candidates => Source::Candidates(v.candidates.clone(), self.slot),
            Page::Snapshots => Source::Snapshots(v.snapshots.clone()),
            Page::Packs if self.driver.read(cx).words.is_some() => {
                Source::Words(self.driver.read(cx).words.as_ref().unwrap().1.clone())
            }
            _ => {
                self.search = Search::default();
                return;
            }
        };
        self.search
            .schedule(v.revision, source, self.value(QUERY, cx).to_owned(), cx)
    }
    fn select(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if i >= self.search.count {
            return;
        }
        self.selected = Some(i);
        if self.page == Page::Phrases {
            self.selected_id = self
                .data(cx)
                .and_then(|v| v.phrases.get(self.search.index(i)).map(|r| r.id))
        }
        self.root.focus(w, cx);
        self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        cx.notify()
    }
    fn list(&self, empty: &'static str, body: impl IntoElement) -> Div {
        let p = self.p;
        let frame = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.card)
            .overflow_hidden();
        if self.search.count == 0 {
            frame.justify_center().items_center().child(caption(
                p,
                if self.search.waiting() {
                    "正在整理…"
                } else {
                    empty
                },
            ))
        } else {
            frame.child(body)
        }
    }
    fn present(&mut self, panel: Panel, w: &mut Window, cx: &mut Context<Self>) {
        if self.panel.is_none() && self.draft.is_none() {
            self.restore = w.focused(cx)
        }
        self.error = None;
        self.restore_consent = false;
        self.panel = Some(panel);
        self.overlay.focus(w, cx);
        cx.notify()
    }
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let cancel_quit = matches!(self.panel, Some(Panel::Confirm(Confirm::Quit)));
        let return_to_review = cancel_quit && !self.quick && self.driver.read(cx).preview.is_some();
        self.panel = return_to_review.then_some(Panel::Review);
        self.restore_consent = false;
        self.error = None;
        if cancel_quit {
            self.driver.update(cx, |d, _| d.quit_requested = false);
        }
        if return_to_review {
            self.overlay.focus(w, cx)
        } else if self.draft.is_some() {
            self.focus(TEXT, w, cx)
        } else {
            self.restore
                .take()
                .unwrap_or_else(|| self.root.clone())
                .focus(w, cx)
        }
        cx.notify()
    }
    fn cancel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        if matches!(self.panel, Some(Panel::Review))
            && let Some(p) = &self.driver.read(cx).preview
        {
            self.submit(Command::CancelImport(p.token), cx);
        } else if self.panel.is_some() {
            self.dismiss(w, cx)
        } else if self.draft.is_some() {
            if self.draft_dirty(cx) {
                self.present(Panel::Confirm(Confirm::DropDraft), w, cx)
            } else {
                self.draft = None;
                self.dismiss(w, cx)
            }
        } else if self.quick {
            w.remove_window()
        } else if !self.value(QUERY, cx).is_empty() {
            self.set(QUERY, "", w, cx)
        } else if self.driver.read(cx).words.is_some() {
            self.back(w, cx)
        }
    }
    fn can_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy(cx) {
            return false;
        }
        if self.panel.is_some() {
            self.cancel(w, cx);
            return false;
        }
        if !self.quick && (self.driver.read(cx).dirty() > 0 || self.draft_dirty(cx)) {
            self.present(Panel::Confirm(Confirm::Close), w, cx);
            return false;
        }
        if !self.quick {
            self.driver.update(cx, |d, _| d.words = None)
        }
        true
    }
    fn confirm(&mut self, which: Confirm, w: &mut Window, cx: &mut Context<Self>) {
        match which {
            Confirm::Quit => cx.quit(),
            Confirm::Close if self.driver.read(cx).dirty() == 0 => w.remove_window(),
            Confirm::Close | Confirm::Discard => {
                self.submit(Command::Discard, cx);
            }
            Confirm::Delete(id) => {
                self.submit(Command::DeletePhrases(vec![id]), cx);
            }
            Confirm::DropDraft => {
                self.draft = None;
                self.dismiss(w, cx)
            }
            Confirm::NewDraft => {
                self.draft = None;
                self.dismiss(w, cx);
                self.edit_phrase(None, w, cx)
            }
            Confirm::Restore(id) => {
                if self.can_restore(id, cx) {
                    self.submit(Command::Restore(id), cx);
                }
            }
            Confirm::Uninstall(id) => {
                self.submit(Command::UninstallPack(id), cx);
            }
            Confirm::Clear => {
                self.submit(Command::ClearHistory, cx);
            }
        }
    }
    fn confirmation(&self, which: Confirm, cx: &Context<Self>) -> Stateful<Div> {
        let v = self.data(cx);
        let (title, message, action) = match which {
            Confirm::Discard => (
                "放弃全部更改？",
                "将重新读取输入法，所有暂存更改都会丢失。".into(),
                "放弃更改",
            ),
            Confirm::Close => (
                "放弃更改并关闭？",
                "尚有未保存的草稿或暂存更改。返回后可继续编辑并点击「立即生效」。".into(),
                "放弃并关闭",
            ),
            Confirm::Quit => (
                "退出微软拼音词库管理器？",
                "未保存的草稿和暂存更改会丢失。".into(),
                "放弃并退出",
            ),
            Confirm::DropDraft | Confirm::NewDraft => (
                "放弃当前草稿？",
                "本次编辑的内容尚未暂存。".into(),
                "放弃草稿",
            ),
            Confirm::Delete(_) => (
                "删除这条短语？",
                "删除将先暂存，点击「立即生效」后写入。".into(),
                "删除",
            ),
            Confirm::Uninstall(id) => (
                "卸载词库包？",
                format!(
                    "将卸载「{}」，保留其他词库和自学习词条。",
                    v.as_ref()
                        .and_then(|v| v.packs.iter().find(|p| p.id == id))
                        .map_or("", |p| p.name.as_str())
                ),
                "卸载",
            ),
            Confirm::Clear => (
                "清理输入历史？",
                format!(
                    "仅清理微软拼音输入历史。操作先暂存，写入前会创建可恢复的快照。当前保留最近 {} 份自动快照。",
                    v.as_ref().map_or(20, |v| v.settings.keep_snapshots)
                ),
                "暂存清理",
            ),
            Confirm::Restore(id) => ("回滚到此快照？", self.restore_summary(id, cx), "确认回滚"),
        };
        let blocked = matches!(which, Confirm::Restore(_)) && self.driver.read(cx).dirty() > 0;
        let enabled = match which {
            Confirm::Restore(id) => self.can_restore(id, cx),
            _ => !self.busy(cx),
        };
        modal(self.p, title)
            .overflow_y_scroll()
            .child(message)
            .when_some(
                match which {
                    Confirm::Restore(id) => self.restore_warning(id, cx),
                    _ => None,
                },
                |m, warning| m.child(warning),
            )
            .when(blocked, |m| {
                m.child(info(
                    self.p,
                    "请先让当前更改生效或放弃更改，再回滚快照。",
                    true,
                ))
            })
            .child(
                toolbar()
                    .justify_end()
                    .child(button(
                        self.p,
                        "cancel",
                        "取消",
                        Standard,
                        !self.busy(cx),
                        cx.listener(|s, _, w, cx| s.dismiss(w, cx)),
                    ))
                    .child(button(
                        self.p,
                        "confirm",
                        action,
                        Danger,
                        enabled,
                        cx.listener(move |s, _, w, cx| s.confirm(which, w, cx)),
                    )),
            )
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shortcut {
    Cancel,
    Find,
    New,
    Save,
    Tab,
    Up,
    Down,
    Enter,
}
fn shortcut(
    key: &str,
    ctrl: bool,
    composition: bool,
    modal: bool,
    quick: bool,
) -> Option<Shortcut> {
    if composition {
        return None;
    }
    match (ctrl, key) {
        (false, "escape") => Some(Shortcut::Cancel),
        (false, "tab") => Some(Shortcut::Tab),
        _ if modal => None,
        (true, "s") => Some(Shortcut::Save),
        (false, "enter") => Some(Shortcut::Enter),
        _ if quick => None,
        (true, "k") => Some(Shortcut::Find),
        (true, "n") => Some(Shortcut::New),
        (false, "up") => Some(Shortcut::Up),
        (false, "down") => Some(Shortcut::Down),
        _ => None,
    }
}
impl Shell {
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.alt || k.modifiers.platform {
            return;
        }
        let focused = self
            .fields
            .iter()
            .position(|f| f.read(cx).focus.is_focused(w));
        let composing = focused.is_some_and(|i| self.fields[i].read(cx).composing());
        let Some(action) = shortcut(
            &k.key,
            k.modifiers.control,
            composing,
            self.panel.is_some(),
            self.quick,
        ) else {
            return;
        };
        match action {
            Shortcut::Cancel => self.cancel(w, cx),
            Shortcut::Tab => {
                if k.modifiers.shift {
                    w.focus_prev(cx)
                } else {
                    w.focus_next(cx)
                }
                if (self.panel.is_some() || self.draft.is_some())
                    && !self.overlay.contains_focused(w, cx)
                {
                    self.overlay.focus(w, cx);
                    if k.modifiers.shift {
                        w.focus_prev(cx);
                        // GPUI places a group handle before its children. If
                        // prev landed outside, wrap from the end of the window.
                        if !self.overlay.contains_focused(w, cx) {
                            w.blur(cx);
                            w.focus_prev(cx);
                        }
                    } else {
                        w.focus_next(cx)
                    }
                    if !self.overlay.contains_focused(w, cx) {
                        self.overlay.focus(w, cx);
                    }
                }
            }
            _ if self.busy(cx) => return,
            Shortcut::Save if self.quick => self.quick_submit(cx),
            Shortcut::Enter if self.quick && focused.is_some() => self.quick_submit(cx),
            Shortcut::Save if self.draft.is_some() => self.save_phrase(true, cx),
            Shortcut::Save if self.driver.read(cx).dirty() > 0 => {
                self.submit(Command::Apply, cx);
            }
            Shortcut::New => self.edit_phrase(None, w, cx),
            _ if self.draft.is_some() => return,
            Shortcut::Find
                if matches!(self.page, Page::Phrases | Page::Candidates)
                    || self.driver.read(cx).words.is_some() =>
            {
                self.fields[QUERY].update(cx, |f, cx| f.select_all(w, cx))
            }
            Shortcut::Up | Shortcut::Down
                if self.search.count > 0 && (focused == Some(QUERY) || self.root.is_focused(w)) =>
            {
                let i = match (action, self.selected) {
                    (Shortcut::Up, Some(i)) => i.saturating_sub(1),
                    (_, Some(i)) => (i + 1).min(self.search.count - 1),
                    _ => 0,
                };
                self.select(i, w, cx)
            }
            Shortcut::Enter if self.root.is_focused(w) && self.page == Page::Snapshots => {
                if let Some(i) = self.selected
                    && let Some(v) = self.data(cx)
                    && let Some(snap) = v.snapshots.get(self.search.index(i))
                {
                    self.present(Panel::Confirm(Confirm::Restore(snap.id)), w, cx);
                }
            }
            Shortcut::Enter if self.root.is_focused(w) && self.page == Page::Phrases => {
                if let Some(i) = self.selected
                    && let Some(v) = self.data(cx)
                    && let Some(item) = v.phrases.get(self.search.index(i))
                {
                    self.edit_phrase(Some((item.id, item.phrase.clone())), w, cx)
                }
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation()
    }
    fn sidebar(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let p = self.p;
        col()
            .w(px(if narrow { 56. } else { 216. }))
            .h_full()
            .flex_shrink_0()
            .px(px(8.))
            .py(px(16.))
            .gap(px(4.))
            .child(
                row()
                    .id("open-quick")
                    .role(Role::Button)
                    .aria_label("快速添加")
                    .h(px(40.))
                    .gap(px(12.))
                    .rounded(px(4.))
                    .pl(px(12.))
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |s| s.border_2().border_color(p.accent))
                    .hover(move |s| s.bg(p.hover))
                    .child(icon("\u{e710}"))
                    .when(!narrow, |e| e.child("快速添加"))
                    .tooltip(move |_, cx| cx.new(|_| Tip("快速添加  ·  Alt+Shift+P", p)).into())
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.driver.update(cx, |d, cx| d.open(Launch::QuickAdd, cx))
                    })),
            )
            .children(PAGES.into_iter().map(|(page, label, glyph)| {
                let active = self.page == page;
                row()
                    .id(label)
                    .role(Role::Tab)
                    .aria_selected(active)
                    .aria_label(label)
                    .h(px(40.))
                    .gap(px(12.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |s| s.border_2().border_color(p.accent))
                    .when(page == Page::Settings, |e| e.mt_auto())
                    .when(active, |e| e.bg(p.pressed))
                    .hover(move |s| s.bg(p.hover))
                    .child(
                        div()
                            .w(px(3.))
                            .h(px(16.))
                            .rounded_full()
                            .when(active, |e| e.bg(p.accent)),
                    )
                    .child(icon(glyph).ml(px(-3.)).text_color(if active && !p.hc {
                        p.accent
                    } else {
                        p.text
                    }))
                    .when(!narrow, |e| e.child(label))
                    .when(narrow, |e| {
                        e.tooltip(move |_, cx| cx.new(|_| Tip(label, p)).into())
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if page == Page::Packs {
                            s.back(w, cx)
                        } else {
                            s.navigate(page, w, cx)
                        }
                    }))
            }))
    }
    fn main_view(&self, w: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let d = self.driver.read(cx);
        let n = d.dirty();
        let ready = !d.busy();
        let title = PAGES.iter().find(|x| x.0 == self.page).map_or("", |x| x.1);
        let bar = toolbar()
            .child(
                grow()
                    .text_size(px(28.))
                    .line_height(px(36.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .when(!ready, |b| b.child(caption(p, "处理中…")))
            .when(n > 0, |b| {
                b.child(badge(p, p.warning, format!("{n} 项待生效")))
            })
            .when(n == 0, |b| {
                b.child(button(
                    p,
                    "refresh",
                    "刷新",
                    Ghost,
                    ready,
                    cx.listener(|s, _, _, cx| {
                        s.submit(Command::Load, cx);
                    }),
                ))
            })
            .when(n > 0, |b| {
                b.child(button(
                    p,
                    "discard",
                    "放弃",
                    Ghost,
                    ready,
                    cx.listener(|s, _, w, cx| s.present(Panel::Confirm(Confirm::Discard), w, cx)),
                ))
            })
            .child(
                button(
                    p,
                    "apply",
                    "立即生效",
                    Primary,
                    n > 0 && ready,
                    cx.listener(|s, _, _, cx| {
                        s.submit(Command::Apply, cx);
                    }),
                )
                .aria_keyshortcuts("Control+S"),
            );
        let mut content = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded_tl(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.stroke)
            .p(px(24.))
            .gap(px(16.))
            .child(bar);
        if let Some((msg, warn)) = &d.banner {
            content = content.child(
                row()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .child(
                        grow()
                            .id("status")
                            .role(Role::Status)
                            .max_h(px(72.))
                            .overflow_y_scroll()
                            .child(info(p, msg.clone(), *warn)),
                    )
                    .child(
                        button(
                            p,
                            "dismiss",
                            "×",
                            Ghost,
                            true,
                            cx.listener(|s, _, _, cx| {
                                s.driver.update(cx, |d, cx| {
                                    d.banner = None;
                                    cx.notify()
                                })
                            }),
                        )
                        .aria_label("关闭消息"),
                    ),
            )
        }
        if let Some(v) = &d.view {
            let body = match self.page {
                Page::Phrases => self.phrases(v, cx),
                Page::Packs => self.packs(v, cx),
                Page::Candidates => self.candidates(v, cx),
                Page::Snapshots => self.snapshots(v, cx),
                Page::Settings => self.settings(v, cx),
            };
            content = content.child(grow().min_h_0().child(body))
        } else {
            content = content.child(card(p).child(if ready {
                "未能加载输入法数据，请点击「刷新」重试。"
            } else {
                "正在读取微软拼音数据…"
            }))
        }
        row()
            .flex_1()
            .min_h_0()
            .child(self.sidebar(w.viewport_size().width < px(900.), cx))
            .child(content)
    }
}
impl Render for Shell {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let dirty = self.driver.read(cx).dirty() > 0;
        let mut base = col()
            .id("shell")
            .role(Role::Application)
            .aria_label("微软拼音词库管理器")
            .track_focus(&self.root)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .relative()
            .overflow_hidden()
            .font(chrome::font_stack())
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(p.text)
            .bg(if self.material { p.tint } else { p.solid })
            .child(chrome::titlebar(p, dirty, self.quick, w.is_maximized()))
            .child(if self.quick {
                self.quick_view(cx)
            } else {
                self.main_view(w, cx)
            });
        let overlay = match &self.panel {
            Some(Panel::Confirm(c)) => Some(self.confirmation(*c, cx)),
            Some(Panel::Name(path)) => Some(self.name_panel(path, cx)),
            Some(Panel::Review) => self.review(cx),
            Some(Panel::Export) => Some(self.export_panel(cx)),
            None => self.draft.as_ref().map(|d| self.editor(d, cx)),
        };
        if let Some(layer) = overlay {
            let side = self.panel.is_none();
            let mut layer = layer.track_focus(&self.overlay).tab_group().occlude();
            if let Some(err) = &self.error {
                layer = layer.child(
                    div()
                        .id("error")
                        .max_h(px(70.))
                        .overflow_y_scroll()
                        .text_color(p.error)
                        .child(err.clone()),
                )
            }
            base = base.child(scrim(p, side).child(layer))
        }
        base
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn input_has_priority_over_global_shortcuts() {
        for k in ["enter", "escape", "s", "n", "k"] {
            assert_eq!(shortcut(k, k.len() == 1, true, false, true), None)
        }
        assert_eq!(
            shortcut("escape", false, false, true, false),
            Some(Shortcut::Cancel)
        );
        assert_eq!(shortcut("s", true, false, true, false), None);
        assert_eq!(
            shortcut("s", true, false, false, true),
            Some(Shortcut::Save)
        );
        assert_eq!(shortcut("n", true, false, false, true), None)
    }
}

// Requires a real Direct3D desktop. Neither the real desktop integration nor
// an Engine is constructed, so this never opens or modifies an IME profile.
#[cfg(all(windows, test))]
#[::core::prelude::v1::test]
#[ignore = "requires a Windows desktop with Direct3D"]
fn windows_render_smoke() {
    use std::{cell::Cell, rc::Rc};
    let passed = Rc::new(Cell::new(false));
    let result = passed.clone();
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            let (driver, requests) = crate::driver::fixture(cx);
            cx.spawn(async move |cx| {
                for quick in [false, true] {
                    let d = driver.clone();
                    let handle = cx
                        .update(|cx| {
                            let mut options = chrome::options(quick, cx);
                            options.show = false;
                            options.focus = false;
                            cx.open_window(options, move |w, cx| {
                                cx.new(|cx| Shell::new(d, quick, w, cx))
                            })
                        })
                        .await
                        .unwrap();
                    let draw = |cx: &mut AsyncApp| {
                        cx.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))
                            .unwrap();
                    };
                    let key = |key, cx: &mut AsyncApp| {
                        cx.update_window(handle.into(), |_, w, cx| {
                            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx)
                        })
                        .unwrap()
                    };
                    draw(cx);
                    if quick {
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.fields[TEXT].read(cx).focus.is_focused(w))
                            })
                            .unwrap();
                        key("tab", cx);
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.fields[CODE].read(cx).focus.is_focused(w));
                                s.set(TEXT, "快速添加", w, cx);
                                s.set(CODE, "kstj", w, cx);
                            })
                            .unwrap();
                        draw(cx);
                        key("ctrl-s", cx);
                        assert!(matches!(requests.try_recv(), Ok((2, Command::QuickAdd(_)))));
                        cx.update(|cx| {
                            driver.update(cx, |d, cx| {
                                d.finish(
                                    Err(mspy_core::Error::new(
                                        mspy_core::ErrorKind::Conflict,
                                        "测试冲突",
                                    )),
                                    cx,
                                )
                            })
                        });
                        draw(cx);
                        handle
                            .update(cx, |s, _, cx| {
                                assert_eq!(s.value(TEXT, cx), "快速添加");
                                assert!(s.error.as_ref().is_some_and(|e| e.contains("测试冲突")));
                            })
                            .unwrap();
                    } else {
                        handle
                            .update(cx, |s, _, _| assert_eq!(s.search.count, 100_000))
                            .unwrap();
                        key("ctrl-k", cx);
                        draw(cx);
                        key("a", cx);
                        draw(cx);
                        handle
                            .update(cx, |s, _, cx| assert_eq!(s.value(QUERY, cx), "a"))
                            .unwrap();
                        let timer = cx.update(|cx| cx.background_executor().clone());
                        for _ in 0..80 {
                            if !handle.update(cx, |s, _, _| s.search.waiting()).unwrap() {
                                break;
                            }
                            timer.timer(std::time::Duration::from_millis(25)).await;
                        }
                        handle
                            .update(cx, |s, _, _| {
                                assert!(!s.search.waiting() && s.search.count == 0)
                            })
                            .unwrap();
                        key("escape", cx);
                        draw(cx);
                        key("ctrl-n", cx);
                        draw(cx);
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.draft.is_some());
                                s.fields[TEXT].update(cx, |f, cx| {
                                    f.focus.focus(w, cx);
                                    f.replace_and_mark_text_in_range(
                                        None,
                                        "pin",
                                        Some(2..2),
                                        w,
                                        cx,
                                    );
                                })
                            })
                            .unwrap();
                        draw(cx);
                        key("escape", cx);
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.draft.is_some() && s.panel.is_none());
                                s.fields[TEXT].update(cx, |f, cx| {
                                    f.replace_text_in_range(None, "拼音🚀", w, cx)
                                });
                                assert_eq!(s.value(TEXT, cx), "拼音🚀");
                                s.fields[TEXT].update(cx, |f, cx| {
                                    f.replace_and_mark_text_in_range(None, "zi", None, w, cx);
                                    assert!(f.composing());
                                });
                                s.focus(CODE, w, cx);
                            })
                            .unwrap();
                        draw(cx);
                        handle
                            .update(cx, |s, _, cx| assert!(!s.fields[TEXT].read(cx).composing()))
                            .unwrap();
                        key("escape", cx);
                        draw(cx);
                        handle
                            .update(cx, |s, w, cx| s.confirm(Confirm::DropDraft, w, cx))
                            .unwrap();
                        handle
                            .update(cx, |s, w, cx| s.present(Panel::Export, w, cx))
                            .unwrap();
                        draw(cx);
                        key("escape", cx);
                        handle
                            .update(cx, |s, w, cx| {
                                s.driver.update(cx, |d, _| {
                                    d.preview = Some(mspy_core::Preview {
                                        token: 1,
                                        accepted: 2,
                                        duplicates: 3,
                                        conflicts: 1,
                                        rejected: 2,
                                        ambiguous: 1,
                                        sample: vec!["拼音".into()],
                                        warnings: vec!["测试预览".into()],
                                    })
                                });
                                s.present(Panel::Review, w, cx);
                            })
                            .unwrap();
                        draw(cx);
                        key("escape", cx);
                        assert!(matches!(
                            requests.try_recv(),
                            Ok((1, Command::CancelImport(1)))
                        ));
                        cx.update(|cx| {
                            driver.update(cx, |d, cx| {
                                d.finish(
                                    Ok(mspy_core::Reply {
                                        view: d.view.clone().unwrap(),
                                        detail: mspy_core::Detail::None,
                                        warnings: vec![],
                                    }),
                                    cx,
                                )
                            })
                        });
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.panel.is_none());
                                s.select(0, w, cx);
                                assert!(s.selected_id.is_some());
                                s.driver.update(cx, |d, cx| {
                                    Arc::make_mut(d.view.as_mut().unwrap()).revision += 1;
                                    cx.notify();
                                });
                            })
                            .unwrap();
                        handle
                            .update(cx, |s, _, _| {
                                assert!(s.selected.is_none() && s.selected_id.is_none());
                            })
                            .unwrap();
                        let id = SnapshotId(1);
                        handle
                            .update(cx, |s, w, cx| {
                                s.present(Panel::Confirm(Confirm::Restore(id)), w, cx);
                                assert!(!s.can_restore(id, cx));
                                s.confirm(Confirm::Restore(id), w, cx);
                                assert!(requests.is_empty());
                            })
                            .unwrap();
                        draw(cx);
                        key("tab", cx);
                        draw(cx);
                        // The checkbox is first. Reverse wrap must reach Cancel
                        // while the destructive action is disabled.
                        let first = handle
                            .update(cx, |_, w, cx| w.focused(cx).unwrap())
                            .unwrap();
                        key("shift-tab", cx);
                        draw(cx);
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(!first.is_focused(w));
                                assert!(
                                    !s.overlay.is_focused(w) && s.overlay.contains_focused(w, cx)
                                );
                            })
                            .unwrap();
                        key("tab", cx);
                        draw(cx);
                        key("space", cx);
                        cx.update_window(handle.into(), |_, w, cx| {
                            w.dispatch_event(
                                PlatformInput::KeyUp(KeyUpEvent {
                                    keystroke: Keystroke::parse("space").unwrap(),
                                }),
                                cx,
                            );
                        })
                        .unwrap();
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.can_restore(id, cx));
                                s.dismiss(w, cx);
                                assert!(!s.restore_consent);
                                s.present(Panel::Confirm(Confirm::Restore(id)), w, cx);
                                assert!(!s.can_restore(id, cx));
                                s.dismiss(w, cx);
                            })
                            .unwrap();
                        for (page, _, _) in PAGES {
                            handle
                                .update(cx, |s, w, cx| s.navigate(page, w, cx))
                                .unwrap();
                            draw(cx)
                        }
                    }
                    handle.update(cx, |_, w, _| w.remove_window()).unwrap()
                }
                result.set(true);
                cx.update(|cx| cx.quit())
            })
            .detach()
        });
    assert!(passed.get());
}
