use super::*;
impl Shell {
    pub(super) fn candidates(&self, v: &ViewData, cx: &Context<Self>) -> Div {
        let p = self.p;
        let pin = self.slot == Slot::Pinned;
        let ready = !self.busy(cx);
        let write = writable(v, self.slot);
        let mut body = page_body().child(
            toolbar()
                .child(segments(
                    p,
                    "candidate-type",
                    ["置顶词", "屏蔽词"],
                    usize::from(!pin),
                    ready,
                    cx.processor(|s, i, _, cx| {
                        s.slot = if i == 0 { Slot::Pinned } else { Slot::Deleted };
                        s.filter(cx);
                        cx.notify()
                    }),
                ))
                .child(grow())
                .child(field(&self.fields[QUERY])),
        );
        if write {
            body = body.child(info(
                p,
                if pin {
                    "此处显示微软拼音已固定的候选词，支持一键取消置顶；原生候选标识由输入法生成，如需自定义固定输出请使用「自定义短语」。"
                } else {
                    "此处显示微软拼音已屏蔽的候选词，支持一键解除屏蔽（屏蔽项以原生标识存储）。"
                },
                false,
            ));
        } else {
            body = body.child(info(
                p,
                format!("{}只读 · {}", slot_name(self.slot), reason(v, self.slot)),
                true,
            ))
        }
        let rows = v.candidates.clone();
        let list = uniform_list(
            "candidates",
            self.search.count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let c = &rows[s.search.index(i)];
                        let id = c.id;
                        list_row(p, i, s.selected == Some(i))
                            .child(grow().truncate().child(c.text.clone()))
                            .when_some(c.code.clone(), |r, code| {
                                r.child(caption(p, code).truncate())
                            })
                            .when_some(c.rank, |r, rank| {
                                r.child(badge(p, p.muted, format!("第 {rank} 位")))
                            })
                            .child(button(
                                p,
                                "remove",
                                if pin { "取消置顶" } else { "解除屏蔽" },
                                Ghost,
                                write && ready,
                                cx.listener(move |s, _, _, cx| {
                                    s.submit(Command::RemoveCandidates(vec![id]), cx);
                                }),
                            ))
                            .on_click(cx.listener(move |s, _, w, cx| s.select(i, w, cx)))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let can_clear = writable(v, Slot::History);
        let size = v.history_bytes.map_or("大小未知".into(), byte_size);
        body.child(self.list("暂无匹配的候选词", list)).child(
            card(p).child(
                toolbar()
                    .child(icon("\u{e81c}"))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .child(format!("输入历史  ·  {size}"))
                            .child(caption(
                                p,
                                if can_clear {
                                    "写入前自动创建可恢复的快照。".into()
                                } else {
                                    reason(v, Slot::History)
                                },
                            )),
                    )
                    .child(button(
                        p,
                        "clear",
                        "清理输入历史",
                        Danger,
                        can_clear && ready && v.history_bytes != Some(0),
                        cx.listener(|s, _, w, cx| s.present(Panel::Confirm(Confirm::Clear), w, cx)),
                    )),
            ),
        )
    }
}
