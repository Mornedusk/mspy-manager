use crate::{chrome, shell::Shell};
use gpui::{App, AppContext, Context, EventEmitter, QuitMode, Task, WindowHandle};
use mspy_core::*;
use mspy_win::{Appearance, Desktop, DesktopEvent, Launch};
use std::{cell::RefCell, rc::Rc, sync::Arc, thread, time::Duration};

pub struct Finished {
    pub command: Command,
    pub success: bool,
}

pub struct Driver {
    configure_desktop: Box<dyn Fn(bool, bool) -> Result<()>>,
    tx: async_channel::Sender<(u64, Command)>,
    pub view: Option<Arc<ViewData>>,
    pub preview: Option<Preview>,
    pub words: Option<(PackId, Arc<[Word]>)>,
    pub banner: Option<(String, bool)>,
    pub appearance: Appearance,
    pub pending: Option<Command>,
    windows: [Option<WindowHandle<Shell>>; 2],
    opening: [bool; 2],
    forced_tray: bool,
    resident: bool,
    pub quit_requested: bool,
    fatal: Rc<RefCell<Option<Error>>>,
}
impl EventEmitter<Finished> for Driver {}

pub fn dirty_count(slots: &[Slot], packs_dirty: bool) -> usize {
    slots.len() + usize::from(packs_dirty)
}

pub fn run(mut engine: Engine, desktop: Desktop, launch: Launch) -> Result<()> {
    let (tx, rx) = async_channel::bounded(1);
    let (out, replies) = async_channel::bounded(1);
    let (done, drained) = async_channel::bounded(1);
    let worker = thread::Builder::new()
        .name("mspy-engine".into())
        .spawn(move || {
            while let Ok((revision, command)) = rx.recv_blocking() {
                if out
                    .send_blocking(engine.execute(revision, command))
                    .is_err()
                {
                    break;
                }
            }
            drop(engine);
            let _ = done.try_send(());
        })?;
    // Ordinary exit joins the worker. Windows can exit before run returns, so
    // also request a drain within GPUI's bounded pre-quit observer interval.
    let guard = Rc::new(desktop);
    let desktop = guard.clone();
    let shutdown = tx.clone();
    let fatal = Rc::new(RefCell::new(None));
    let startup = fatal.clone();
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            let stop = tx.clone();
            let events = desktop.events();
            let appearance = mspy_win::appearance();
            let banner = appearance
                .as_ref()
                .err()
                .map(|e| (format!("读取系统外观失败 · {e}"), true));
            let driver = cx.new(|_| Driver {
                configure_desktop: Box::new(move |tray, hotkey| desktop.configure(tray, hotkey)),
                tx,
                view: None,
                preview: None,
                words: None,
                banner,
                appearance: appearance.unwrap_or(Appearance {
                    dark: false,
                    high_contrast: false,
                    transparency: false,
                    accent_rgb: None,
                    system_colors: None,
                }),
                windows: [None; 2],
                opening: [false; 2],
                forced_tray: launch == Launch::Tray,
                resident: false,
                pending: None,
                quit_requested: false,
                fatal: startup,
            });
            let owner = driver.clone();
            cx.on_window_closed(move |cx, id| {
                owner.update(cx, |d, _| {
                    for item in &mut d.windows {
                        if item.is_some_and(|h| h.window_id() == id) {
                            *item = None
                        }
                    }
                })
            })
            .detach();
            driver.update(cx, |d, cx| {
                if launch != Launch::Tray {
                    d.open(launch, cx)
                }
                d.submit(Command::Load, cx);
            });
            let listener = driver.clone();
            let desktop_task = cx.spawn(async move |cx| {
                while let Ok(event) = events.recv().await {
                    cx.update(|cx| listener.update(cx, |d, cx| d.event(event, cx)));
                }
            });
            let reply_task = cx.spawn(async move |cx| {
                while let Ok(result) = replies.recv().await {
                    cx.update(|cx| driver.update(cx, |d, cx| d.finish(result, cx)));
                }
                cx.update(|cx| {
                    driver.update(cx, |d, cx| {
                        d.pending = None;
                        d.warn("数据服务意外停止，请重新启动应用。".into(), cx);
                    })
                });
            });
            // Cancel both listeners before waiting so a final reply or the
            // closed channel cannot trigger a window update during shutdown.
            let mut listeners = Some((desktop_task, reply_task));
            cx.on_app_quit(move |_| {
                stop.close();
                drop(listeners.take());
                let drained = drained.clone();
                async move {
                    let _ = drained.recv().await;
                }
            })
            .detach();
        });
    shutdown.close();
    worker
        .join()
        .map_err(|_| Error::new(ErrorKind::Platform, "数据服务意外停止"))?;
    drop(guard);
    let result = fatal.borrow_mut().take();
    match result {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl Driver {
    pub fn dirty(&self) -> usize {
        self.view
            .as_ref()
            .map_or(0, |v| dirty_count(&v.dirty, v.packs_dirty))
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn settings(&self) -> Settings {
        self.view
            .as_ref()
            .map(|v| v.settings.clone())
            .unwrap_or_default()
    }
    pub fn submit(&mut self, cmd: Command, cx: &mut Context<Self>) -> bool {
        if self.busy() {
            return false;
        }
        if self.preview.is_some()
            && !matches!(cmd, Command::AcceptImport { .. } | Command::CancelImport(_))
        {
            self.warn("请先完成或取消导入预览。".into(), cx);
            return false;
        }
        let revision = self.view.as_ref().map_or(0, |v| v.revision);
        if self.tx.try_send((revision, cmd.clone())).is_err() {
            self.warn("数据服务不可用，请重试。".into(), cx);
            return false;
        }
        self.pending = Some(cmd);
        cx.notify();
        true
    }
    fn mode(&self, cx: &mut App) {
        cx.set_quit_mode(if self.resident || self.opening.contains(&true) {
            QuitMode::Explicit
        } else {
            QuitMode::LastWindowClosed
        })
    }
    fn configure(&mut self, cx: &mut Context<Self>) {
        let s = self.settings();
        let tray = self.forced_tray || s.tray;
        match (self.configure_desktop)(tray, s.quick_add_hotkey) {
            Ok(()) => self.resident = tray,
            Err(e) => {
                // Registration can fail as a unit. Keep a requested tray reachable even
                // when another process owns Alt+Shift+P.
                let fallback = s.quick_add_hotkey && (self.configure_desktop)(tray, false).is_ok();
                if fallback {
                    self.resident = tray
                }
                if tray && !self.resident {
                    self.open(Launch::Main, cx)
                }
                self.warn(
                    format!(
                        "托盘或全局快捷键设置失败 · {e}{}",
                        if fallback {
                            "（已关闭快捷键，可手动快录）"
                        } else {
                            ""
                        }
                    ),
                    cx,
                );
            }
        }
        self.mode(cx);
    }
    fn warn(&mut self, message: String, cx: &mut Context<Self>) {
        if !self.opening.contains(&true) && self.windows.iter().all(Option::is_none) {
            self.open(Launch::Main, cx)
        }
        self.banner = Some((message, true));
        cx.notify()
    }
    pub fn refresh_appearance(&mut self, cx: &mut Context<Self>) {
        match mspy_win::appearance() {
            Ok(a) => self.appearance = a,
            Err(e) => self.warn(e.to_string(), cx),
        }
        cx.notify()
    }
    fn event(&mut self, e: DesktopEvent, cx: &mut Context<Self>) {
        match e {
            DesktopEvent::Open(Launch::Tray) => {
                self.forced_tray = true;
                self.configure(cx)
            }
            DesktopEvent::Open(target) => self.open(target, cx),
            DesktopEvent::AppearanceChanged => self.refresh_appearance(cx),
            DesktopEvent::Warning(msg) => {
                if msg.contains("任务栏托盘图标") {
                    self.resident = false;
                    self.mode(cx);
                }
                self.warn(msg, cx)
            }
            DesktopEvent::Quit => {
                self.quit_requested = true;
                self.check_quit(cx)
            }
        }
    }
    fn check_quit(&mut self, cx: &mut Context<Self>) {
        if !self.quit_requested || self.busy() {
            return;
        }
        if self.windows.iter().all(Option::is_none)
            && self.dirty() == 0
            && !self.opening.contains(&true)
        {
            cx.quit();
            return;
        }
        let target = if self.windows[1].is_some() {
            Launch::QuickAdd
        } else {
            Launch::Main
        };
        self.open(target, cx);
        cx.notify()
    }
    pub fn both_open(&self) -> bool {
        self.windows.iter().all(Option::is_some)
    }
    pub fn open(&mut self, target: Launch, cx: &mut Context<Self>) {
        let quick = target == Launch::QuickAdd;
        let i = usize::from(quick);
        if self.opening[i] {
            return;
        }
        if let Some(handle) = self.windows[i] {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |shell, w, cx| {
                    w.activate_window();
                    shell.activated(w, cx)
                });
            });
            return;
        }
        self.opening[i] = true;
        self.mode(cx);
        let options = chrome::options(quick, cx);
        let driver = cx.entity();
        let pending = cx.open_window(options, move |w, cx| {
            cx.new(|cx| Shell::new(driver, quick, w, cx))
        });
        cx.spawn(async move |weak, cx| {
            let result = pending.await;
            let _ = weak.update(cx, |d, cx| {
                d.opening[i] = false;
                match result {
                    Ok(h) => {
                        d.windows[i] = Some(h);
                        cx.activate(true);
                        if d.quit_requested {
                            d.check_quit(cx)
                        }
                    }
                    Err(e) => {
                        let msg = format!("无法打开窗口 · {e}");
                        if d.windows.iter().all(Option::is_none)
                            && !d.resident
                            && !d.opening.contains(&true)
                        {
                            *d.fatal.borrow_mut() = Some(Error::new(ErrorKind::Platform, msg));
                            cx.quit();
                        } else {
                            cx.defer(move |_| mspy_win::show_error(&msg))
                        }
                    }
                }
                d.mode(cx);
            });
        })
        .detach()
    }
    pub(crate) fn finish(&mut self, result: Result<Reply>, cx: &mut Context<Self>) {
        let Some(command) = self.pending.take() else {
            return;
        };
        let success = result.is_ok();
        match result {
            Err(e) => {
                self.quit_requested = false;
                if matches!(command, Command::CancelImport(_))
                    || (matches!(command, Command::AcceptImport { .. })
                        && e.kind == ErrorKind::Changed)
                {
                    self.preview = None
                }
                self.warn(e.to_string(), cx);
                if matches!(command, Command::Load) {
                    self.mode(cx)
                }
            }
            Ok(reply) => {
                let old = self.settings();
                let first = self.view.is_none();
                let new = reply.view.settings.clone();
                self.view = Some(reply.view);
                let mut notices = reply.warnings;
                let mut warning = !notices.is_empty();
                if matches!(
                    command,
                    Command::AcceptImport { .. } | Command::CancelImport(_)
                ) {
                    self.preview = None
                }
                let message = match reply.detail {
                    Detail::Preview(p) => {
                        self.preview = Some(p);
                        None
                    }
                    Detail::Words { pack, rows } => {
                        self.words = Some((pack, rows));
                        None
                    }
                    Detail::Exported(n) if matches!(command, Command::ExportBundle { .. }) => {
                        Some(format!("已导出完整迁移包（含 {n} 项短语与词库包）"))
                    }
                    Detail::Exported(n) if matches!(command, Command::ExportUdl { .. }) => {
                        Some(format!("已导出 {n} 条词库词条"))
                    }
                    Detail::Exported(n) => Some(format!("已导出 {n} 条短语")),
                    Detail::BundleImported { phrases, packs } => Some(if phrases + packs > 0 {
                        format!(
                            "已导入 {phrases} 条短语与 {packs} 个词库包，点击「立即生效」写入输入法。"
                        )
                    } else {
                        "迁移包中的短语与词库包均已存在，已同步应用设置。".into()
                    }),
                    Detail::Applied { report } => {
                        warning |= report.warning.is_some() || report.reload != Reload::Observed;
                        notices.extend(report.warning);
                        Some(
                            match report.reload {
                                Reload::Observed => "已写入，检测到输入法重新加载。",
                                Reload::Pending => {
                                    "已写入，等待输入法重新加载。可切换输入法后检查。"
                                }
                                Reload::Unavailable => {
                                    "已写入，无法确认输入法是否已重新加载。请重新登录后检查。"
                                }
                            }
                            .into(),
                        )
                    }
                    Detail::None => match command {
                        Command::Discard => Some("已放弃暂存的更改".into()),
                        Command::SaveSettings(_) => Some("设置已保存".into()),
                        Command::Load | Command::CancelImport(_) => None,
                        _ if self.dirty() > 0 => {
                            Some("更改已暂存，点击「立即生效」写入输入法。".into())
                        }
                        _ => None,
                    },
                };
                if let Some(s) = message {
                    notices.insert(0, s)
                }
                if !notices.is_empty() {
                    self.banner = Some((notices.join("  ·  "), warning))
                } else if !first {
                    self.banner = None
                }
                if first || new.tray != old.tray || new.quick_add_hotkey != old.quick_add_hotkey {
                    if old.tray != new.tray && !first {
                        self.forced_tray = false
                    }
                    self.configure(cx);
                }
                if warning
                    && (matches!(command, Command::QuickAdd(_))
                        || self.windows.iter().all(Option::is_none)
                            && !self.opening.contains(&true))
                {
                    self.open(Launch::Main, cx)
                }
            }
        }
        cx.emit(Finished { command, success });
        cx.notify();
        self.check_quit(cx)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Stamp {
    revision: u64,
    generation: u64,
}

pub enum Source {
    Phrases(Arc<[PhraseRow]>, bool),
    Words(Arc<[Word]>),
    Candidates(Arc<[Candidate]>, Slot),
}
impl Source {
    fn filter(self, query: &str) -> Vec<usize> {
        match self {
            Self::Phrases(rows, conflict) => {
                let mut ids = filter_phrases(&rows, query);
                if conflict {
                    ids.retain(|i| rows[*i].conflict)
                }
                ids
            }
            Self::Words(rows) => filter_words(&rows, query),
            Self::Candidates(rows, slot) => {
                let q = query.trim().to_lowercase();
                rows.iter()
                    .enumerate()
                    .filter_map(|(i, c)| {
                        (c.slot == slot
                            && (q.is_empty()
                                || c.text.to_lowercase().contains(&q)
                                || c.code
                                    .as_ref()
                                    .is_some_and(|s| s.to_lowercase().contains(&q))))
                        .then_some(i)
                    })
                    .collect()
            }
        }
    }
}
#[derive(Default)]
pub struct Search {
    stamp: Stamp,
    task: Option<Task<()>>,
    indices: Option<Vec<usize>>,
    pub count: usize,
}
impl Search {
    pub fn index(&self, i: usize) -> usize {
        self.indices.as_ref().map_or(i, |rows| rows[i])
    }
    pub fn waiting(&self) -> bool {
        self.task.is_some()
    }
    fn accept(&mut self, stamp: Stamp, indices: Vec<usize>) -> bool {
        if stamp != self.stamp {
            return false;
        }
        self.count = indices.len();
        self.indices = Some(indices);
        self.task = None;
        true
    }
    pub fn schedule(&mut self, revision: u64, source: Source, q: String, cx: &mut Context<Shell>) {
        self.stamp = Stamp {
            revision,
            generation: self.stamp.generation.wrapping_add(1),
        };
        let stamp = self.stamp;
        self.task = None;
        self.indices = None;
        self.count = 0;
        if q.trim().is_empty() {
            match &source {
                Source::Phrases(rows, false) => {
                    self.count = rows.len();
                    return;
                }
                Source::Words(rows) => {
                    self.count = rows.len();
                    return;
                }
                _ => {}
            }
        }
        let executor = cx.background_executor().clone();
        self.task = Some(cx.spawn(async move |weak, cx| {
            if !q.is_empty() {
                executor.timer(Duration::from_millis(36)).await
            }
            let indices = executor.spawn(async move { source.filter(&q) }).await;
            let _ = weak.update(cx, |s, cx| {
                if s.search.accept(stamp, indices) {
                    cx.notify()
                }
            });
        }));
    }
}

#[cfg(test)]
pub(crate) fn fixture(
    cx: &mut App,
) -> (
    gpui::Entity<Driver>,
    async_channel::Receiver<(u64, Command)>,
) {
    let (tx, requests) = async_channel::bounded(1);
    let view = ViewData {
        revision: 1,
        dirty: vec![],
        packs_dirty: false,
        capabilities: Slot::ALL
            .into_iter()
            .map(|slot| {
                (
                    slot,
                    Capability {
                        readable: true,
                        writable: true,
                        reason: None,
                    },
                )
            })
            .collect(),
        phrases: (1..=100_000)
            .map(|i| PhraseRow {
                id: RowId(i),
                phrase: Phrase {
                    code: "ms".into(),
                    text: format!("拼音测试 {i}"),
                    rank: 1,
                },
                conflict: i % 3 == 0,
            })
            .collect(),
        packs: vec![Pack {
            id: PackId(1),
            name: "示例词库".into(),
            enabled: true,
            revision: 1,
            words: 1,
            contributed: 1,
        }]
        .into(),
        candidates: vec![Candidate {
            id: RowId(1),
            text: "拼音".into(),
            slot: Slot::Pinned,
            code: None,
            rank: None,
        }]
        .into(),
        history_bytes: Some(128),
        settings: Settings::default(),
    };
    let driver = cx.new(|_| Driver {
        configure_desktop: Box::new(|_, _| Ok(())),
        tx,
        view: Some(Arc::new(view)),
        preview: None,
        words: None,
        banner: None,
        appearance: mspy_win::appearance().unwrap(),
        windows: [None; 2],
        opening: [false; 2],
        forced_tray: false,
        resident: false,
        pending: None,
        quit_requested: false,
        fatal: Rc::new(RefCell::new(None)),
    });
    (driver, requests)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_only_edits_require_confirmation() {
        assert_eq!(dirty_count(&[], false), 0);
        assert_eq!(dirty_count(&[], true), 1);
        assert_eq!(dirty_count(&[Slot::Udp, Slot::History], true), 3)
    }
    #[test]
    fn late_results_cannot_replace_new_query_or_data() {
        let stamp = Stamp {
            revision: 8,
            generation: 2,
        };
        let mut s = Search {
            stamp,
            ..Default::default()
        };
        assert!(s.accept(stamp, vec![3, 7]));
        assert!(!s.accept(
            Stamp {
                revision: 7,
                ..stamp
            },
            vec![]
        ));
        assert!(!s.accept(
            Stamp {
                generation: 1,
                ..stamp
            },
            vec![0]
        ));
        assert_eq!(s.index(1), 7)
    }
}
