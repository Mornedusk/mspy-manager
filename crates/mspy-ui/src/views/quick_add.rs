use super::*;
fn builtin_disabled(view: &ViewData) -> bool {
    view.phrase_groups.iter().any(|g| g.builtin && !g.enabled)
}
impl Shell {
    pub(super) fn quick_submit(&mut self, cx: &mut Context<Self>) {
        if self.busy(cx)
            || self.driver.read(cx).dirty() > 0
            || self.driver.read(cx).preview.is_some()
            || self.fields.iter().any(|f| f.read(cx).composing())
        {
            return;
        }
        if !self
            .data(cx)
            .is_some_and(|v| writable(&v, Slot::Udp) && !builtin_disabled(&v))
        {
            return;
        }
        let rank = self.value(RANK, cx).trim().parse().unwrap_or(0);
        match phrases::validate(self.value(CODE, cx), self.value(TEXT, cx), rank) {
            Ok(phrase) => {
                self.submit(Command::QuickAdd(phrase), cx);
            }
            Err(msg) => self.error = Some(msg.into()),
        }
        cx.notify()
    }
    pub(super) fn quick_view(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let d = self.driver.read(cx);
        let disabled = d.view.as_deref().is_some_and(builtin_disabled);
        let blocked = disabled || d.dirty() > 0 || d.preview.is_some();
        let write = d.view.as_ref().is_some_and(|v| writable(v, Slot::Udp));
        let message = if disabled {
            "内置短语分组已停用，请先在主窗口的「管理分组」中启用。".into()
        } else if blocked {
            "请先在主窗口处理待生效更改或导入预览。".into()
        } else if let Some(err) = &self.error {
            err.clone()
        } else if d.busy() {
            "正在处理…".into()
        } else if !write {
            d.view.as_ref().map_or(
                "无法加载数据，请打开主窗口重试。".into(),
                |v| reason(v, Slot::Udp),
            )
        } else {
            d.banner.as_ref().filter(|(_, warn)| *warn).map_or_else(
                || "回车换行 · Ctrl+Enter / Ctrl+S 保存 · Esc 关闭".into(),
                |(msg, _)| msg.clone(),
            )
        };
        let len = self.value(TEXT, cx).encode_utf16().count();
        col()
            .flex_1()
            .gap(px(10.))
            .px(px(20.))
            .pt(px(6.))
            .pb(px(14.))
            .child(
                toolbar()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(caption(p, "输入码"))
                            .child(self.fields[CODE].clone()),
                    )
                    .child(
                        col()
                            .w(px(104.))
                            .gap(px(4.))
                            .child(caption(p, "候选位（1–9）"))
                            .child(self.fields[RANK].clone()),
                    ),
            )
            .child(
                col()
                    .gap(px(4.))
                    .child(
                        toolbar().child(caption(p, "短语内容")).child(grow()).child(
                            caption(p, format!("{len} / {}", phrases::MAX_PHRASE_LEN))
                                .when(len > phrases::MAX_PHRASE_LEN, |c| c.text_color(p.error)),
                        ),
                    )
                    .child(self.fields[TEXT].clone()),
            )
            .child(
                toolbar()
                    .child(
                        grow()
                            .id("quick-status")
                            .role(Role::Status)
                            .max_h(px(52.))
                            .overflow_y_scroll()
                            .child(
                                caption(p, message).when(self.error.is_some() || blocked, |b| {
                                    b.text_color(p.error)
                                }),
                            ),
                    )
                    .when(blocked || !write, |b| {
                        b.child(button(
                            p,
                            "open",
                            "主窗口",
                            Ghost,
                            true,
                            cx.listener(|s, _, _, cx| {
                                s.driver.update(cx, |d, cx| d.open(Launch::Main, cx))
                            }),
                        ))
                    })
                    .child(button(
                        p,
                        "quick-save",
                        "保存并生效",
                        Primary,
                        write && !blocked && !d.busy(),
                        cx.listener(|s, _, _, cx| s.quick_submit(cx)),
                    )),
            )
    }
}
