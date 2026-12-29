use super::*;
use mspy_core::Snapshot;

const CONSENT: &str = "我了解回滚会覆盖该快照之后新学习的词条或记录（回滚前会自动备份当前状态）";

fn requires_consent(slots: &[Slot]) -> bool {
    slots.iter().any(|s| matches!(s, Slot::Udl | Slot::History))
}
// Gregorian calendar, March-based 400-year eras. The contract supplies a
// UTC epoch, so keep the zone explicit instead of assuming a local offset.
fn timestamp(ms: u64) -> String {
    let t = ms / 1000;
    let days = t / 86400 + 719468;
    let era = days / 146097;
    let day = days % 146097;
    let year = (day - day / 1460 + day / 36524 - day / 146096) / 365;
    let ordinal = day - (365 * year + year / 4 - year / 100);
    let march_month = (5 * ordinal + 2) / 153;
    let date = ordinal - (153 * march_month + 2) / 5 + 1;
    let month = (march_month + 2) % 12 + 1;
    let year = year + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02}  {:02}:{:02} UTC",
        t / 3600 % 24,
        t / 60 % 60
    )
}
impl Shell {
    fn snapshot<'a>(&self, id: SnapshotId, cx: &'a App) -> Option<&'a Snapshot> {
        self.driver
            .read(cx)
            .view
            .as_ref()?
            .snapshots
            .iter()
            .find(|s| s.id == id)
    }
    pub(super) fn can_restore(&self, id: SnapshotId, cx: &App) -> bool {
        matches!(self.panel, Some(Panel::Confirm(Confirm::Restore(active))) if active == id)
            && !self.busy(cx)
            && self.driver.read(cx).dirty() == 0
            && self
                .snapshot(id, cx)
                .is_some_and(|s| !requires_consent(&s.slots) || self.restore_consent)
    }
    pub(super) fn restore_warning(&self, id: SnapshotId, cx: &Context<Self>) -> Option<Div> {
        let snapshot = self.snapshot(id, cx)?;
        if !requires_consent(&snapshot.slots) {
            return None;
        }
        let p = self.p;
        let checked = self.restore_consent;
        let checkbox = row()
            .id("restore-consent")
            .role(Role::CheckBox)
            .aria_label(CONSENT)
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .gap(px(8.))
            .p(px(6.))
            .rounded(px(4.))
            .when(!self.busy(cx), |b| {
                b.focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .focus_visible(move |s| s.border_2().border_color(p.accent))
                    .hover(move |s| s.bg(p.hover))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.restore_consent = !s.restore_consent;
                        cx.notify()
                    }))
            })
            .child(icon(if checked { "\u{e73d}" } else { "\u{e739}" }))
            .child(grow().child(CONSENT));
        Some(col().flex_shrink_0().gap(px(8.))
            .child(info(p, "回滚将覆盖快照范围内的用户词库或输入历史。快照中不存在的文件会被删除，之后新增的数据可能丢失。", true))
            .child(checkbox))
    }
    pub(super) fn restore_summary(&self, id: SnapshotId, cx: &App) -> String {
        self.snapshot(id, cx)
            .map(|s| {
                let names = s
                    .slots
                    .iter()
                    .map(|s| slot_name(*s))
                    .collect::<Vec<_>>()
                    .join("、");
                format!(
                    "将用「{}」（{}）恢复{}。回滚前会创建当前数据的安全快照。",
                    s.label,
                    timestamp(s.unix_ms),
                    names
                )
            })
            .unwrap_or_else(|| "快照不存在，请刷新。".into())
    }
    pub(super) fn snapshots(&self, v: &ViewData, cx: &Context<Self>) -> Div {
        let p = self.p;
        let ready = !self.busy(cx);
        let snapshots = v.snapshots.clone();
        let list = uniform_list(
            "snapshots",
            self.search.count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let snap = &snapshots[s.search.index(i)];
                        let id = snap.id;
                        list_row(p, i, s.selected == Some(i))
                            .h(px(86.))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(6.))
                                    .child(
                                        toolbar()
                                            .child(
                                                grow()
                                                    .truncate()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(snap.label.clone()),
                                            )
                                            .child(caption(p, timestamp(snap.unix_ms)))
                                            .child(caption(p, byte_size(snap.bytes))),
                                    )
                                    .child(
                                        row().gap(px(6.)).children(
                                            snap.slots
                                                .iter()
                                                .map(|slot| badge(p, p.muted, slot_name(*slot))),
                                        ),
                                    ),
                            )
                            .child(button(
                                p,
                                "rollback",
                                "回滚",
                                Standard,
                                ready,
                                cx.listener(move |s, _, w, cx| {
                                    s.present(Panel::Confirm(Confirm::Restore(id)), w, cx)
                                }),
                            ))
                            .on_click(cx.listener(move |s, _, w, cx| s.select(i, w, cx)))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        page_body()
            .child(toolbar().child(field(&self.fields[LABEL])).child(button(
                p,
                "snapshot",
                "＋ 创建快照",
                Standard,
                ready && !self.value(LABEL, cx).trim().is_empty(),
                cx.listener(|s, _, _, cx| {
                    s.submit(
                        Command::TakeSnapshot(s.value(LABEL, cx).trim().to_owned()),
                        cx,
                    );
                }),
            )))
            .child(caption(
                p,
                format!(
                    "共 {} 份快照  ·  手动快照永久保留，自动快照保留最近 {} 份。",
                    v.snapshots.len(),
                    v.settings.keep_snapshots
                ),
            ))
            .child(self.list("还没有快照，可在上方创建。", list))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn consent_required_for_either_learning_slot() {
        assert!(!requires_consent(&[Slot::Udp, Slot::Pinned, Slot::Deleted]));
        assert!(requires_consent(&[Slot::Udp, Slot::Udl]));
        assert!(requires_consent(&[Slot::History]));
    }
    #[::core::prelude::v1::test]
    fn utc_epoch_and_leap_day() {
        assert_eq!(timestamp(0), "1970-01-01  00:00 UTC");
        assert_eq!(timestamp(1709164800000), "2024-02-29  00:00 UTC")
    }
}
