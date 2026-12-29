use super::*;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn priority_badge(p: Palette, index: usize) -> Div {
    caption(p, format!("#{}", index + 1))
        .rounded_full()
        .bg(p.hover)
        .px(px(8.))
        .py(px(3.))
        .flex_shrink_0()
}

impl Shell {
    pub(super) fn priorities(
        &self,
        pack: &Pack,
        index: usize,
        total: usize,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let id = pack.id;
        let enabled = pack.enabled;
        let ready = !self.busy(cx);
        row()
            .gap(px(4.))
            .children(
                [
                    (true, "↑", "提高优先级", index > 0),
                    (false, "↓", "降低优先级", index + 1 < total),
                ]
                .into_iter()
                .map(|(up, label, action, movable)| {
                    button(
                        p,
                        label,
                        label,
                        Ghost,
                        ready && movable,
                        cx.listener(move |s, _, _, cx| {
                            s.submit(Command::MovePartition { id, up }, cx);
                        }),
                    )
                    .w(px(30.))
                    .px_0()
                    .aria_label(format!("{action} · {}", pack.name))
                }),
            )
            .child(toggle(
                p,
                "enable",
                format!("启用 {}", pack.name),
                enabled,
                ready,
                cx.listener(move |s, _, _, cx| {
                    s.submit(
                        Command::EnablePack {
                            id,
                            enabled: !enabled,
                        },
                        cx,
                    );
                }),
            ))
    }

    pub(super) fn partition_actions(&self, pack: &Pack, cx: &Context<Self>) -> Div {
        let p = self.p;
        let id = pack.id;
        let name = pack.name.clone();
        let ready = !self.busy(cx) && !self.picking;
        let (dialog, label) = match pack.kind {
            PartitionKind::Phrase => (Dialog::ImportPhrases, "更新"),
            PartitionKind::Dict => (Dialog::ImportPack, "更新词库"),
        };
        row()
            .gap(px(4.))
            .child(
                button(
                    p,
                    "rename",
                    "重命名",
                    Ghost,
                    ready,
                    cx.listener(move |s, _, w, cx| {
                        s.start_name(Panel::Rename(id), &name, w, cx);
                    }),
                )
                .px(px(8.)),
            )
            .child(
                button(
                    p,
                    "update",
                    label,
                    Standard,
                    ready,
                    cx.listener(move |s, _, w, cx| s.choose(dialog, Some(id), w, cx)),
                )
                .px(px(8.)),
            )
            .when(pack.builtin, |r| r.child(badge(p, p.muted, "内置")))
            .when(!pack.builtin, |r| {
                r.child(
                    button(
                        p,
                        "delete",
                        "删除",
                        Danger,
                        ready,
                        cx.listener(move |s, _, w, cx| {
                            s.present(Panel::Confirm(Confirm::Uninstall(id)), w, cx)
                        }),
                    )
                    .px(px(8.)),
                )
            })
    }

    pub(super) fn groups(&self, v: &ViewData, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let ready = !self.busy(cx);
        let groups = &v.phrase_groups;
        modal(p, "管理分组")
            .w(px(830.))
            .child(toolbar().child(field(&self.fields[NAME])).child(button(
                p,
                "create",
                "＋ 新建分组",
                Primary,
                ready && !self.value(NAME, cx).trim().is_empty(),
                cx.listener(|s, _, _, cx| s.submit_name(cx)),
            )))
            .child(caption(
                p,
                "越靠前优先级越高。停用后会保留本地短语，应用时跳过该分组。",
            ))
            .child(
                col()
                    .id("groups")
                    .min_h_0()
                    .gap(px(6.))
                    .overflow_y_scroll()
                    .children(groups.iter().enumerate().map(|(i, group)| {
                        row()
                            .id(("group", group.id.0 as usize))
                            .gap(px(10.))
                            .p(px(10.))
                            .flex_shrink_0()
                            .rounded(px(6.))
                            .bg(p.card)
                            .border_1()
                            .border_color(p.stroke)
                            .child(priority_badge(p, i))
                            .child(
                                grow()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(group.name.clone()),
                            )
                            .child(badge(
                                p,
                                if group.enabled { p.accent } else { p.muted },
                                group.source.label(),
                            ))
                            .child(caption(p, format!("{} 条", group.words)).flex_shrink_0())
                            .child(self.priorities(group, i, groups.len(), cx))
                            .child(self.partition_actions(group, cx))
                    })),
            )
            .child(toolbar().justify_end().child(button(
                p,
                "close",
                "完成",
                Standard,
                ready,
                cx.listener(|s, _, w, cx| s.dismiss(w, cx)),
            )))
    }

    pub(super) fn group_chips(
        &self,
        v: &ViewData,
        draft: Option<&Draft>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.p;
        let current = draft.map(|d| d.group).or(self.group_filter);
        let picker = draft.is_some();
        let all = (!picker).then(|| (None, format!("全部 ({})", v.phrases.len()), true));
        let groups = v.phrase_groups.iter().map(|group| {
            let suffix = if group.enabled { "" } else { " (停用)" };
            let mut name: String = group
                .name
                .graphemes(true)
                .take(if picker { 17 } else { 12 })
                .collect();
            if name.len() < group.name.len() {
                name.push('…');
            }
            let label = if picker {
                format!("{name}{suffix}")
            } else {
                format!(
                    "{name} · {} ({}){suffix}",
                    group.source.label(),
                    group.words
                )
            };
            (Some(group.id), label, group.enabled)
        });
        row()
            .id(if picker {
                "group-picker"
            } else {
                "group-filter"
            })
            .flex_wrap()
            .gap(px(6.))
            .max_h(px(104.))
            .overflow_y_scroll()
            .children(all.into_iter().chain(groups).map(|(id, label, enabled)| {
                let selected = id == current;
                let key = id.map_or("all".to_owned(), |id| format!("group-{}", id.0));
                button(
                    p,
                    SharedString::from(key),
                    label,
                    Standard,
                    !self.busy(cx),
                    cx.listener(move |s, _, _, cx| {
                        if picker {
                            if let (Some(d), Some(id)) = (&mut s.draft, id) {
                                d.group = id;
                                s.error = None;
                            }
                        } else {
                            s.group_filter = id;
                            s.selected_id = None;
                            s.filter(cx);
                        }
                        cx.notify();
                    }),
                )
                .role(Role::Tab)
                .aria_selected(selected)
                .rounded_full()
                .h(px(28.))
                .px(px(10.))
                .text_size(px(12.))
                .when(!enabled, |b| b.text_color(p.muted))
                .when(selected, |b| b.bg(p.selected).border_color(p.accent))
                .max_w(px(if picker { 296. } else { 340. }))
                .overflow_hidden()
            }))
    }
}
