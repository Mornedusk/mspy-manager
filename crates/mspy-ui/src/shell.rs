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
    Command, ConflictPolicy, Format, ImportRequest, Pack, PackId, PartitionKind, Phrase, RowId,
    Settings, Slot, Target, Theme, ViewData, WordRow,
};
use mspy_win::{Backdrop, Dialog, Launch};
use std::{path::PathBuf, sync::Arc};

#[path = "views/candidates.rs"]
mod candidates;
#[path = "views/import.rs"]
mod import;
#[path = "views/packs.rs"]
mod packs;
#[path = "views/partitions.rs"]
mod partitions;
#[path = "views/phrases.rs"]
mod phrases;
#[path = "views/quick_add.rs"]
mod quick_add;
#[path = "views/settings.rs"]
mod settings;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Phrases,
    Packs,
    Candidates,
    Settings,
}
const PAGES: [(Page, &str, &str); 4] = [
    (Page::Phrases, "自定义短语", "\u{e8d2}"),
    (Page::Packs, "词库包", "\u{e8f1}"),
    (Page::Candidates, "候选词", "\u{e8ef}"),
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
}
const CLEAR_NOTICE: &str =
    "仅清理微软拼音输入历史。此操作会清空历史记录，建议清理前先导出所需词库。";
#[derive(Clone, Copy)]
enum ExportKind {
    Phrases,
    Udl,
}
enum Panel {
    Export(ExportKind),
    Groups,
    Rename(PackId),
    NewPartition(PartitionKind),
    Name(PartitionKind, PathBuf),
    Review,
    Confirm(Confirm),
}
struct Draft {
    id: Option<RowId>,
    original: Phrase,
    original_group: PackId,
    group: PackId,
}

const QUERY: usize = 0;
const TEXT: usize = 1;
const CODE: usize = 2;
const NAME: usize = 3;
const RANK: usize = 4;
const WORD: usize = 5;
const PINYIN: usize = 6;
const WEIGHT: usize = 7;
const FIELDS: [&str; 8] = [
    "搜索  ·  Ctrl+K",
    "短语内容",
    "输入码",
    "名称",
    "候选位",
    "词条（2–12 汉字）",
    "拼音（留空自动注音）",
    "权重（可选）",
];

pub struct Shell {
    driver: Entity<Driver>,
    quick: bool,
    page: Page,
    p: Palette,
    requested: Backdrop,
    material: bool,
    fields: [Entity<Field>; FIELDS.len()],
    root: FocusHandle,
    overlay: FocusHandle,
    restore: Option<FocusHandle>,
    pub search: Search,
    scroll: UniformListScrollHandle,
    revision: Option<u64>,
    selected: Option<usize>,
    selected_id: Option<RowId>,
    conflicts: bool,
    group_filter: Option<PackId>,
    group_create_name: Option<String>,
    editing_word: Option<RowId>,
    slot: Slot,
    draft: Option<Draft>,
    panel: Option<Panel>,
    picking: bool,
    rank: u16,
    policy: ConflictPolicy,
    ambiguous: bool,
    import_file: Option<ImportRequest>,
    error: Option<String>,
    apply_after: bool,
}
fn readable(v: &ViewData, slot: Slot) -> bool {
    v.capabilities.get(&slot).is_some_and(|c| c.readable)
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
fn row_action(button: Stateful<Div>, group: &SharedString, selected: bool) -> Stateful<Div> {
    button.px(px(8.)).when(!selected, |b| {
        b.opacity(0.)
            .group_hover(group.clone(), |b| b.opacity(1.))
            .focus(|b| b.opacity(1.))
    })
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
        let fields = std::array::from_fn(|i| Field::new(FIELDS[i], i == TEXT, p, w, cx));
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
            group_filter: None,
            group_create_name: None,
            editing_word: None,
            slot: Slot::Pinned,
            draft: None,
            panel: None,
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
            shell.focus(CODE, w, cx)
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
            self.focus(CODE, w, cx)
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
            if !self.quick
                && matches!(e.command, Command::BrowsePack(_))
                && self.driver.read(cx).words.is_some()
            {
                self.back(w, cx);
            }
            if (self.quick || self.draft.is_some() || self.panel.is_some())
                && (self.quick == matches!(e.command, Command::QuickAdd(_))
                    || matches!(e.command, Command::Load))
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
                self.close_quick(w)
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
                self.page = Page::Packs;
                self.filter(cx);
                if !self.fields[WORD].read(cx).focus.is_focused(w) {
                    self.focus(QUERY, w, cx)
                }
            }
            Command::PutWord { pack, .. } | Command::DeleteWords { pack, .. }
                if self
                    .driver
                    .read(cx)
                    .words
                    .as_ref()
                    .is_some_and(|(open, _)| open == pack) =>
            {
                self.clear_word(w, cx);
                self.focus(WORD, w, cx);
                self.submit(Command::BrowsePack(*pack), cx);
            }
            Command::CreatePartition {
                kind: PartitionKind::Phrase,
                ..
            } if matches!(self.panel, Some(Panel::Groups)) => {
                self.set(NAME, "", w, cx);
                self.focus(NAME, w, cx);
            }
            Command::CreatePartition { .. } | Command::RenamePartition { .. } => {
                self.dismiss(w, cx)
            }
            Command::PreviewImport(_) => {
                self.policy = ConflictPolicy::KeepExisting;
                self.ambiguous = false;
                self.present(Panel::Review, w, cx)
            }
            Command::Discard if matches!(self.panel, Some(Panel::Confirm(Confirm::Close))) => {
                self.driver.update(cx, |d, _| d.words = None);
                w.remove_window()
            }
            Command::AcceptImport { .. }
            | Command::CancelImport(_)
            | Command::ExportPhrases { .. }
            | Command::ExportUdl { .. }
            | Command::ClearHistory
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
        if self.driver.read(cx).words.is_some() {
            self.clear_word(w, cx);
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
        }
        if self.quick {
            return;
        }
        self.selected = None;
        let Some(v) = data else { return };
        self.group_filter = self
            .group_filter
            .filter(|id| v.phrase_groups.iter().any(|g| g.id == *id));
        self.scroll = UniformListScrollHandle::new();
        let source = match self.page {
            Page::Phrases => Source::Phrases(v.phrases.clone(), self.group_filter, self.conflicts),
            Page::Candidates => Source::Candidates(v.candidates.clone(), self.slot),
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
        if matches!(self.panel, Some(Panel::Groups))
            && matches!(
                panel,
                Panel::Rename(_) | Panel::Confirm(Confirm::Uninstall(_)) | Panel::Review
            )
        {
            self.group_create_name = Some(self.value(NAME, cx).to_owned());
        }
        self.panel = Some(panel);
        self.overlay.focus(w, cx);
        cx.notify()
    }
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let cancel_quit = matches!(self.panel, Some(Panel::Confirm(Confirm::Quit)));
        let return_to_review = cancel_quit && !self.quick && self.driver.read(cx).preview.is_some();
        self.panel = return_to_review.then_some(Panel::Review);
        self.error = None;
        if cancel_quit {
            self.driver.update(cx, |d, _| d.quit_requested = false);
        }
        if return_to_review {
            self.overlay.focus(w, cx)
        } else if let Some(name) = self.group_create_name.take() {
            self.panel = Some(Panel::Groups);
            self.set(NAME, &name, w, cx);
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
            self.close_quick(w)
        } else if self.editing_word.is_some() {
            self.clear_word(w, cx);
            self.focus(WORD, w, cx);
        } else if !self.value(QUERY, cx).is_empty() {
            self.set(QUERY, "", w, cx)
        } else if self.driver.read(cx).words.is_some() {
            self.back(w, cx)
        }
    }
    fn close_quick(&self, w: &mut Window) {
        mspy_win::restore_quick_add_return();
        w.remove_window()
    }
    fn can_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy(cx) {
            return false;
        }
        if self.panel.is_some() {
            self.cancel(w, cx);
            return false;
        }
        let resident = self.driver.read(cx).is_resident();
        if !self.quick && (self.draft_dirty(cx) || (!resident && self.driver.read(cx).dirty() > 0))
        {
            self.present(Panel::Confirm(Confirm::Close), w, cx);
            return false;
        }
        if self.quick {
            mspy_win::restore_quick_add_return();
        } else {
            self.driver.update(cx, |d, _| d.words = None)
        }
        true
    }
    fn confirm(&mut self, which: Confirm, w: &mut Window, cx: &mut Context<Self>) {
        match which {
            Confirm::Quit => cx.quit(),
            Confirm::Close if self.driver.read(cx).dirty() == 0 => {
                self.driver.update(cx, |d, _| d.words = None);
                w.remove_window()
            }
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
                "重新读取输入法？",
                "将放弃候选词和历史记录的暂存更改。已保存的本地短语和词库会保留，并重新计算待生效内容。".into(),
                "重新读取",
            ),
            Confirm::Close => (
                "关闭窗口？",
                "本地短语和词库已保存，待生效内容可稍后应用。未保存的草稿和暂存的候选词、历史记录更改会丢失。".into(),
                "关闭",
            ),
            Confirm::Quit => (
                "退出微软拼音词库管理器？",
                "本地短语和词库会保留。未保存的草稿和暂存的候选词、历史记录更改会丢失。".into(),
                "退出",
            ),
            Confirm::DropDraft | Confirm::NewDraft => (
                "放弃当前草稿？",
                "本次编辑的内容尚未保存。".into(),
                "放弃草稿",
            ),
            Confirm::Delete(_) => (
                "删除这条短语？",
                "将从本地分组中删除此短语。点击「立即生效」可同步到输入法。".into(),
                "删除",
            ),
            Confirm::Uninstall(id) => {
                let pack = v.as_ref().and_then(|v| v.phrase_groups.iter().chain(v.packs.iter()).find(|p| p.id == id));
                let title = if pack.is_some_and(|p| p.kind == PartitionKind::Phrase) { "删除短语分组？" } else { "删除词库？" };
                (title, format!("将从本地删除「{}」及其中全部条目，其他分组、词库和自学习词条不受影响。此操作无法撤销。", pack.map_or("", |p| p.name.as_str())), "删除")
            }
            Confirm::Clear => ("清理输入历史？", CLEAR_NOTICE.into(), "暂存清理"),
        };
        let enabled = !self.busy(cx);
        modal(self.p, title)
            .overflow_y_scroll()
            .child(message)
            .child(
                toolbar()
                    .justify_end()
                    .child(button(
                        self.p,
                        "cancel",
                        "取消",
                        Standard,
                        enabled,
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
        (true, "s") | (true, "enter") => Some(Shortcut::Save),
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
        if k.key == "enter" && !composing && focused == Some(NAME) && !self.busy(cx) {
            self.submit_name(cx);
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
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
            Shortcut::Enter | Shortcut::Save
                if matches!(focused, Some(WORD | PINYIN | WEIGHT))
                    && (action == Shortcut::Enter
                        || self.editing_word.is_some()
                        || [WORD, PINYIN, WEIGHT]
                            .iter()
                            .any(|&i| !self.value(i, cx).is_empty())) =>
            {
                self.save_word(cx)
            }
            Shortcut::Save if self.quick => self.quick_submit(cx),
            Shortcut::Enter if self.quick && matches!(focused, Some(CODE | RANK)) => {
                if self.value(TEXT, cx).is_empty() {
                    self.focus(TEXT, w, cx)
                } else {
                    self.quick_submit(cx)
                }
            }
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
            Shortcut::Enter if self.root.is_focused(w) && self.page == Page::Packs => {
                if let Some(i) = self.selected
                    && let Some((_, rows)) = &self.driver.read(cx).words
                    && let Some(item) = rows.get(self.search.index(i)).cloned()
                {
                    self.edit_word(&item, w, cx)
                }
            }
            Shortcut::Enter if self.root.is_focused(w) && self.page == Page::Phrases => {
                if let Some(i) = self.selected
                    && let Some(v) = self.data(cx)
                    && let Some(item) = v.phrases.get(self.search.index(i))
                {
                    self.edit_phrase(Some(item), w, cx)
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
                        mspy_win::clear_quick_add_return();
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
                        if s.busy(cx) {
                            return;
                        }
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
                    "重新读取",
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
            .when(self.quick, |root| {
                root.bg(p.flyout).border_1().border_color(p.divider)
            })
            .when(!self.quick, |root| {
                root.bg(if self.material { p.tint } else { p.solid })
            })
            .child(chrome::titlebar(p, dirty, self.quick, w.is_maximized()))
            .child(if self.quick {
                self.quick_view(cx)
            } else {
                self.main_view(w, cx)
            });
        let overlay = match &self.panel {
            Some(Panel::Confirm(c)) => Some(self.confirmation(*c, cx)),
            Some(Panel::Groups) => self.data(cx).map(|v| self.groups(&v, cx)),
            Some(Panel::Name(..) | Panel::NewPartition(_) | Panel::Rename(_)) => {
                Some(self.name_panel(cx))
            }
            Some(Panel::Review) => self.review(cx),
            Some(Panel::Export(kind)) => Some(self.export_panel(*kind, cx)),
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
                            if quick {
                                assert!(matches!(
                                    options.window_background,
                                    WindowBackgroundAppearance::Opaque
                                ));
                            }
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
                                assert_eq!(s.requested, Backdrop::Solid);
                                assert!(!s.material);
                                assert!(s.fields[CODE].read(cx).focus.is_focused(w));
                                s.set(CODE, "kstj", w, cx);
                            })
                            .unwrap();
                        key("enter", cx);
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.fields[TEXT].read(cx).focus.is_focused(w));
                                s.focus(CODE, w, cx);
                            })
                            .unwrap();
                        assert!(requests.try_recv().is_err());
                        key("tab", cx);
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.fields[RANK].read(cx).focus.is_focused(w));
                            })
                            .unwrap();
                        key("tab", cx);
                        handle
                            .update(cx, |s, w, cx| {
                                assert!(s.fields[TEXT].read(cx).focus.is_focused(w));
                                s.set(TEXT, "快速添加", w, cx);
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
                        handle.update(cx, |s,w,cx| {
                            s.set(TEXT, &"字".repeat(498), w, cx);
                            s.focus(TEXT,w,cx);
                        }).unwrap();
                        draw(cx);
                        key("enter",cx);
                        key("enter",cx);
                        draw(cx);
                        assert!(requests.is_empty());
                        key("ctrl-enter",cx);
                        assert!(matches!(
                            requests.try_recv(),
                            Ok((2, Command::QuickAdd(phrase)))
                                if phrase.text.ends_with("\n\n") && phrase.text.encode_utf16().count() == 500
                        ));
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
                                assert_eq!(s.draft.as_ref().unwrap().group, PackId(2));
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
                            .update(cx, |s, w, cx| {
                                s.present(Panel::Export(ExportKind::Phrases), w, cx)
                            })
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
                        handle
                            .update(cx, |s, w, cx| {
                                s.navigate(Page::Packs, w, cx);
                                s.present(Panel::Export(ExportKind::Udl), w, cx);
                            })
                            .unwrap();
                        draw(cx);
                        key("tab", cx);
                        draw(cx);
                        // Reverse wrap from the first format should reach Cancel.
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
                                s.picked(
                                    Dialog::ExportUdlRime,
                                    None,
                                    Ok(Some("test.tsv".into())),
                                    w,
                                    cx,
                                );
                            })
                            .unwrap();
                        assert!(matches!(
                            requests.try_recv(),
                            Ok((2, Command::ExportUdl { format: Format::Rime, path }))
                                if path == std::path::Path::new("test.tsv")
                        ));
                        cx.update(|cx| {
                            driver.update(cx, |d, cx| {
                                d.finish(
                                    Ok(mspy_core::Reply {
                                        view: d.view.clone().unwrap(),
                                        detail: mspy_core::Detail::Exported(42),
                                        warnings: vec![],
                                    }),
                                    cx,
                                )
                            })
                        });
                        handle
                            .update(cx, |s, _, cx| {
                                assert!(s.panel.is_none());
                                assert_eq!(
                                    s.driver.read(cx).banner,
                                    Some(("已导出 42 条词库词条".into(), false))
                                );
                            })
                            .unwrap();
                        smoke_partitions(handle, &driver, &requests, draw, key, cx);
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

#[cfg(all(windows, test))]
fn smoke_partitions(
    handle: WindowHandle<Shell>,
    driver: &Entity<Driver>,
    requests: &async_channel::Receiver<(u64, Command)>,
    draw: impl Fn(&mut AsyncApp),
    key: impl Fn(&'static str, &mut AsyncApp) -> bool,
    cx: &mut AsyncApp,
) {
    let finish = |detail, cx: &mut AsyncApp| {
        cx.update(|cx| {
            driver.update(cx, |d, cx| {
                d.finish(
                    Ok(mspy_core::Reply {
                        view: d.view.clone().unwrap(),
                        detail,
                        warnings: vec![],
                    }),
                    cx,
                )
            })
        });
    };

    handle
        .update(cx, |s, w, cx| {
            s.navigate(Page::Phrases, w, cx);
            s.start_name(Panel::Groups, "草稿", w, cx);
        })
        .unwrap();
    draw(cx);
    handle
        .update(cx, |s, w, cx| {
            s.start_name(Panel::Rename(PackId(3)), "搜狗导入", w, cx)
        })
        .unwrap();
    draw(cx);
    key("escape", cx);
    handle
        .update(cx, |s, w, cx| {
            assert!(matches!(s.panel, Some(Panel::Groups)));
            assert_eq!(s.value(NAME, cx), "草稿");
            s.picked(
                Dialog::ImportPhrases,
                Some(PackId(3)),
                Ok(Some("更新.txt".into())),
                w,
                cx,
            );
        })
        .unwrap();
    assert!(matches!(
        requests.try_recv(),
        Ok((
            2,
            Command::PreviewImport(ImportRequest {
                target: Target::UpdatePack(PackId(3)),
                ..
            })
        ))
    ));
    finish(
        mspy_core::Detail::Preview(mspy_core::Preview {
            token: 2,
            accepted: 1,
            duplicates: 0,
            conflicts: 0,
            rejected: 0,
            ambiguous: 0,
            sample: vec![],
            warnings: vec![],
        }),
        cx,
    );
    draw(cx);
    key("escape", cx);
    assert!(matches!(
        requests.try_recv(),
        Ok((2, Command::CancelImport(2)))
    ));
    finish(mspy_core::Detail::None, cx);
    handle
        .update(cx, |s, w, cx| {
            assert!(matches!(s.panel, Some(Panel::Groups)));
            s.dismiss(w, cx);
            s.picked(
                Dialog::ImportPhrases,
                None,
                Ok(Some("新短语.txt".into())),
                w,
                cx,
            );
        })
        .unwrap();
    draw(cx);
    handle
        .update(cx, |s, _, cx| assert_eq!(s.value(NAME, cx), "新短语"))
        .unwrap();
    key("enter", cx);
    assert!(
        matches!(requests.try_recv(),Ok((2,Command::PreviewImport(ImportRequest { target:Target::NewPhraseGroup(name),format:Format::Auto,.. }))) if name=="新短语")
    );
    finish(
        mspy_core::Detail::Preview(mspy_core::Preview {
            token: 3,
            accepted: 1,
            duplicates: 0,
            conflicts: 0,
            rejected: 0,
            ambiguous: 0,
            sample: vec![],
            warnings: vec![],
        }),
        cx,
    );
    draw(cx);
    key("escape", cx);
    assert!(matches!(
        requests.try_recv(),
        Ok((2, Command::CancelImport(3)))
    ));
    finish(mspy_core::Detail::None, cx);
    handle
        .update(cx, |s, w, cx| {
            s.group_filter = Some(PackId(3));
            s.edit_phrase(None, w, cx);
            assert_eq!(s.draft.as_ref().unwrap().group, PackId(3));
            s.set(CODE, "cs", w, cx);
            s.set(TEXT, "第一行\n\n第三行", w, cx);
            s.save_phrase(false, cx);
        })
        .unwrap();
    assert!(
        matches!(requests.try_recv(),Ok((2,Command::PutPhrase { group:Some(PackId(3)), value,.. })) if value.text=="第一行\n\n第三行")
    );
    finish(mspy_core::Detail::None, cx);
    let pack = PackId(1);
    let entry = WordRow {
        id: RowId(99),
        word: mspy_core::Word {
            text: "拼音".into(),
            syllables: vec!["pin".into(), "yin".into()],
            weight: Some(8),
        },
    };
    handle
        .update(cx, |s, w, cx| {
            s.navigate(Page::Packs, w, cx);
            s.start_name(Panel::NewPartition(PartitionKind::Dict), "新词库", w, cx);
        })
        .unwrap();
    draw(cx);
    key("enter", cx);
    assert!(
        matches!(requests.try_recv(),Ok((2,Command::CreatePartition { kind: PartitionKind::Dict, name })) if name == "新词库")
    );
    finish(mspy_core::Detail::None, cx);
    handle
        .update(cx, |s, _, cx| {
            assert!(s.submit(Command::BrowsePack(pack), cx))
        })
        .unwrap();
    assert!(matches!(
        requests.try_recv(),
        Ok((2, Command::BrowsePack(PackId(1))))
    ));
    finish(
        mspy_core::Detail::Words {
            pack,
            rows: [entry.clone()].into(),
        },
        cx,
    );
    draw(cx);
    handle
        .update(cx, |s, w, cx| {
            assert_eq!(s.search.count, 1);
            s.set(QUERY, "pin", w, cx);
            s.edit_word(&entry, w, cx);
            assert_eq!(s.value(PINYIN, cx), "pin yin");
            assert_eq!(s.value(WEIGHT, cx), "8");
        })
        .unwrap();
    draw(cx);
    key("enter", cx);
    assert!(matches!(
        requests.try_recv(),
        Ok((
            2,
            Command::PutWord {
                pack: PackId(1),
                id: Some(RowId(99)),
                weight: Some(8),
                ..
            }
        ))
    ));
    finish(mspy_core::Detail::None, cx);
    assert!(matches!(
        requests.try_recv(),
        Ok((2, Command::BrowsePack(PackId(1))))
    ));
    finish(
        mspy_core::Detail::Words {
            pack,
            rows: [entry].into(),
        },
        cx,
    );
    handle
        .update(cx, |s, _, cx| {
            assert_eq!(s.value(QUERY, cx), "pin");
            assert!(s.editing_word.is_none());
            assert!(
                [WORD, PINYIN, WEIGHT]
                    .iter()
                    .all(|&i| s.value(i, cx).is_empty())
            );
            assert_eq!(s.driver.read(cx).banner, Some(("已更新词条".into(), false)));
            assert!(s.submit(
                Command::DeleteWords {
                    pack,
                    ids: vec![RowId(99)]
                },
                cx
            ));
        })
        .unwrap();
    assert!(matches!(
        requests.try_recv(),
        Ok((2, Command::DeleteWords { .. }))
    ));
    finish(mspy_core::Detail::None, cx);
    assert!(matches!(
        requests.try_recv(),
        Ok((2, Command::BrowsePack(PackId(1))))
    ));
    finish(
        mspy_core::Detail::Words {
            pack,
            rows: Arc::default(),
        },
        cx,
    );
    draw(cx);
}
