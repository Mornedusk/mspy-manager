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
                "主窗口使用 Windows 11 云母效果。",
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
        let migration = card(p).child(setting(
            p,
            "整包备份与换机迁移",
            "将本软件维护的全部自定义短语、词库包（含启停状态）与应用设置导出为单个 .mspy.json 文件，在新电脑导入即可继续使用。",
            row()
                .gap(px(8.))
                .child(button(
                    p,
                    "export-bundle",
                    "导出迁移包",
                    Primary,
                    ready,
                    cx.listener(|s, _, w, cx| s.choose(Dialog::ExportBundle, None, w, cx)),
                ))
                .child(button(
                    p,
                    "import-bundle",
                    "导入迁移包",
                    Standard,
                    ready,
                    cx.listener(|s, _, w, cx| s.choose(Dialog::ImportBundle, None, w, cx)),
                )),
        ));
        let diagnostics = card(p).children(Slot::ALL.into_iter().map(|slot| {
            let read = readable(v, slot);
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
                .child(heading("数据迁移"))
                .child(migration)
                .child(heading("外观"))
                .child(appearance)
                .child(heading("快捷与托盘"))
                .child(shortcut)
                .child(heading("系统与协议诊断"))
                .child(diagnostics),
        )
    }
}
