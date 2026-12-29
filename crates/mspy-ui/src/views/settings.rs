use super::*;
fn setting(
    p: Palette,
    title: &'static str,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    toolbar()
        .min_h(px(40.))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(title)
                .child(caption(p, description)),
        )
        .child(control)
}
impl Shell {
    fn save_setting(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Settings)) {
        let mut settings = self.driver.read(cx).settings();
        edit(&mut settings);
        self.submit(Command::SaveSettings(settings), cx);
    }
    pub(super) fn settings(&self, v: &ViewData, cx: &Context<Self>) -> Div {
        let p = self.p;
        let ready = !self.busy(cx);
        let settings = &v.settings;
        let keep = settings.keep_snapshots;
        let themes = [Theme::System, Theme::Light, Theme::Dark];
        let index = themes
            .iter()
            .position(|t| *t == settings.theme)
            .unwrap_or(0);
        let appearance = card(p)
            .child(setting(
                p,
                "主题",
                if p.hc {
                    "当前使用系统高对比度配色"
                } else {
                    "更改应用配色"
                },
                segments(
                    p,
                    "themes",
                    ["跟随系统", "浅色", "深色"],
                    index,
                    ready,
                    cx.processor(move |s, i, _, cx| s.save_setting(cx, |v| v.theme = themes[i])),
                ),
            ))
            .child(setting(
                p,
                "透明背景",
                "主窗口使用云母，快速添加使用亚克力。",
                toggle(
                    p,
                    "material",
                    "透明背景",
                    settings.backdrop,
                    ready,
                    cx.listener(|s, _, _, cx| s.save_setting(cx, |v| v.backdrop = !v.backdrop)),
                ),
            ));
        let shortcut = card(p)
            .child(setting(
                p,
                "全局快速添加",
                "应用运行时按 Alt+Shift+P",
                toggle(
                    p,
                    "hotkey",
                    "全局快速添加",
                    settings.quick_add_hotkey,
                    ready,
                    cx.listener(|s, _, _, cx| {
                        s.save_setting(cx, |v| v.quick_add_hotkey = !v.quick_add_hotkey)
                    }),
                ),
            ))
            .child(setting(
                p,
                "系统托盘常驻",
                "关闭主窗口后仍可使用全局快捷键。",
                toggle(
                    p,
                    "tray",
                    "系统托盘常驻",
                    settings.tray,
                    ready,
                    cx.listener(|s, _, _, cx| s.save_setting(cx, |v| v.tray = !v.tray)),
                ),
            ));
        let retention = card(p).child(setting(
            p,
            "保留自动快照",
            "5–100 份，不影响手动快照。",
            row()
                .gap(px(12.))
                .child(
                    button(
                        p,
                        "less",
                        "−",
                        Standard,
                        ready && keep > 5,
                        cx.listener(|s, _, _, cx| {
                            s.save_setting(cx, |v| {
                                v.keep_snapshots = v.keep_snapshots.saturating_sub(1).max(5)
                            })
                        }),
                    )
                    .aria_label("减少自动快照"),
                )
                .child(format!("{keep} 份"))
                .child(
                    button(
                        p,
                        "more",
                        "＋",
                        Standard,
                        ready && keep < 100,
                        cx.listener(|s, _, _, cx| {
                            s.save_setting(cx, |v| {
                                v.keep_snapshots = v.keep_snapshots.saturating_add(1).min(100)
                            })
                        }),
                    )
                    .aria_label("增加自动快照"),
                ),
        ));
        let diagnostics = card(p).children(Slot::ALL.into_iter().map(|slot| {
            let read = v.capabilities.get(&slot).is_some_and(|c| c.readable);
            let write = writable(v, slot);
            let label = match slot {
                Slot::Udp => "自定义短语  UDP",
                Slot::Udl => "用户词库  UDL",
                _ => slot_name(slot),
            };
            let desc = v
                .capabilities
                .get(&slot)
                .and_then(|c| c.reason.clone())
                .unwrap_or_else(|| {
                    if write {
                        "可正常管理".into()
                    } else {
                        reason(v, slot)
                    }
                });
            setting(
                p,
                label,
                desc,
                row()
                    .gap(px(8.))
                    .child(badge(
                        p,
                        if read { p.success } else { p.warning },
                        if read { "可读" } else { "不可读" },
                    ))
                    .child(badge(
                        p,
                        if write { p.success } else { p.warning },
                        if write { "可写" } else { "不可写" },
                    )),
            )
        }));
        page_body().child(
            col()
                .id("settings")
                .min_h_0()
                .flex_1()
                .gap(px(12.))
                .overflow_y_scroll()
                .child(heading("外观"))
                .child(appearance)
                .child(heading("快捷与托盘"))
                .child(shortcut)
                .child(heading("备份策略"))
                .child(retention)
                .child(heading("系统与协议诊断"))
                .child(diagnostics),
        )
    }
}
