use super::*;
use raw_window_handle::HasWindowHandle;
use std::path::Path;
impl Shell {
    pub(super) fn choose(
        &mut self,
        dialog: Dialog,
        update: Option<PackId>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy(cx) || self.picking {
            return;
        }
        self.picking = true;
        let revision = self.revision;
        let weak = cx.weak_entity();
        w.defer(cx, move |w, cx| {
            let _ = weak.update(cx, |_, cx| {
                // Only the STA worker enters the native modal loop.
                let picker = HasWindowHandle::window_handle(&*w)
                    .map(|handle| mspy_win::choose_file_async(handle, dialog));
                cx.spawn_in(w, async move |weak, cx| {
                    let result = match picker {
                        Ok(rx) => match rx.recv().await {
                            Ok(result) => result.map_err(|e| e.to_string()),
                            Err(_) => Err("文件选择窗口意外关闭，请重试。".into()),
                        },
                        Err(e) => Err(e.to_string()),
                    };
                    // A closed window no longer has a shell to update.
                    let _ = weak.update_in(cx, |s, w, cx| {
                        s.picking = false;
                        // A forwarded launch or quit can replace the panel.
                        let active = match dialog {
                            Dialog::ImportPack | Dialog::ImportPhrases => s.panel.is_none(),
                            _ => matches!(s.panel, Some(Panel::Export)),
                        };
                        if !active {
                            return;
                        }
                        let result = if matches!(result, Ok(Some(_)))
                            && (s.revision != revision || s.busy(cx))
                        {
                            Err("选择文件期间数据已变化，请重新选择。".into())
                        } else {
                            result
                        };
                        s.picked(dialog, update, result, w, cx);
                    });
                })
                .detach();
            });
        })
    }
    fn picked(
        &mut self,
        dialog: Dialog,
        update: Option<PackId>,
        result: Result<Option<PathBuf>, String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(None) => return,
            Err(e) => {
                self.error = Some(e.clone());
                self.driver.update(cx, |d, cx| {
                    d.banner = Some((e, true));
                    cx.notify()
                })
            }
            Ok(Some(path)) => match dialog {
                Dialog::ImportPack if update.is_none() => {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    self.set(NAME, &name, w, cx);
                    self.present(Panel::Name(path), w, cx);
                    self.fields[NAME].update(cx, |f, cx| f.select_all(w, cx));
                }
                Dialog::ImportPhrases | Dialog::ImportPack => {
                    let target = update.map_or(Target::Phrases, Target::UpdatePack);
                    self.preview(path, target, cx)
                }
                _ => {
                    let format = match dialog {
                        Dialog::ExportDat => Format::MsDat,
                        Dialog::ExportSogou => Format::SogouText,
                        Dialog::ExportRime => Format::Rime,
                        _ => Format::Text,
                    };
                    self.submit(
                        Command::ExportPhrases {
                            path,
                            format,
                            selection: None,
                        },
                        cx,
                    );
                }
            },
        }
        cx.notify()
    }
    fn preview(&mut self, path: PathBuf, target: Target, cx: &mut Context<Self>) {
        self.import_file = Some(path.clone());
        self.submit(
            Command::PreviewImport(ImportRequest {
                path,
                target,
                format: Format::Auto,
            }),
            cx,
        );
    }
    pub(super) fn name_panel(&self, path: &Path, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let path = path.to_owned();
        let enabled = !self.busy(cx);
        modal(p, "导入新词库")
            .child(caption(p, path.display().to_string()).truncate())
            .child("词库名称")
            .child(self.fields[NAME].clone())
            .child(
                toolbar()
                    .justify_end()
                    .child(button(
                        p,
                        "cancel",
                        "取消",
                        Standard,
                        enabled,
                        cx.listener(|s, _, w, cx| s.cancel(w, cx)),
                    ))
                    .child(button(
                        p,
                        "preview",
                        "预览词条",
                        Primary,
                        enabled && !self.value(NAME, cx).trim().is_empty(),
                        cx.listener(move |s, _, _, cx| {
                            let name = s.value(NAME, cx).trim().to_owned();
                            s.preview(path.clone(), Target::NewPack(name), cx)
                        }),
                    )),
            )
    }
    pub(super) fn export_panel(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let enabled = !self.busy(cx);
        modal(p, "导出全部短语")
            .child(caption(
                p,
                "选择文件格式，导出当前短语（包含已暂存的更改）。",
            ))
            .children(
                [
                    ("微软拼音  ·  .dat", Dialog::ExportDat),
                    ("搜狗短语  ·  TXT", Dialog::ExportSogou),
                    ("Rime  ·  TSV", Dialog::ExportRime),
                    ("纯文本  ·  TXT", Dialog::ExportText),
                ]
                .into_iter()
                .map(|(label, kind)| {
                    button(
                        p,
                        label,
                        label,
                        Standard,
                        enabled,
                        cx.listener(move |s, _, w, cx| s.choose(kind, None, w, cx)),
                    )
                    .justify_start()
                }),
            )
            .child(toolbar().justify_end().child(button(
                p,
                "cancel",
                "取消",
                Ghost,
                enabled,
                cx.listener(|s, _, w, cx| s.cancel(w, cx)),
            )))
    }
    pub(super) fn review(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let p = self.p;
        let preview = self.driver.read(cx).preview.as_ref()?;
        let token = preview.token;
        let enabled = !self.busy(cx);
        let file = self.import_file.as_ref().map_or(String::new(), |path| {
            format!("{}  ·  自动识别格式", path.display())
        });
        let policies = [
            ConflictPolicy::KeepExisting,
            ConflictPolicy::Replace,
            ConflictPolicy::Reject,
        ];
        let current = policies
            .iter()
            .position(|policy| *policy == self.policy)
            .unwrap_or(0);
        let details = col()
            .id("details")
            .min_h_0()
            .gap(px(12.))
            .overflow_y_scroll()
            .child(caption(p, file).truncate())
            .child(
                toolbar().justify_between().children(
                    [
                        ("可导入", preview.accepted, p.success),
                        ("重复", preview.duplicates, p.muted),
                        ("冲突", preview.conflicts, p.warning),
                        ("已拒绝", preview.rejected, p.error),
                        ("多音字", preview.ambiguous, p.warning),
                    ]
                    .into_iter()
                    .map(|(label, n, color)| {
                        col()
                            .gap(px(4.))
                            .child(heading(n.to_string()).text_color(color))
                            .child(caption(p, label))
                    }),
                ),
            )
            .children(
                preview
                    .warnings
                    .iter()
                    .map(|msg| info(p, msg.clone(), true)),
            )
            .when(!preview.sample.is_empty(), |b| {
                b.child(
                    col()
                        .gap(px(4.))
                        .p(px(12.))
                        .rounded(px(6.))
                        .bg(p.hover)
                        .child(caption(p, "样例"))
                        .children(
                            preview
                                .sample
                                .iter()
                                .take(8)
                                .map(|s| div().truncate().child(s.clone())),
                        ),
                )
            })
            .when(preview.conflicts > 0, |b| {
                b.child("遇到冲突时")
                    .child(segments(
                        p,
                        "policy",
                        ["保留现有", "替换冲突", "拒绝导入"],
                        current,
                        enabled,
                        cx.processor(move |s, i, _, cx| {
                            s.policy = policies[i];
                            cx.notify()
                        }),
                    ))
                    .when(current == 1, |b| {
                        b.child(
                            caption(p, "只替换已预览的短语冲突，不覆盖自学习词条。")
                                .text_color(p.warning),
                        )
                    })
            })
            .when(preview.ambiguous > 0, |b| {
                b.child(
                    button(
                        p,
                        "allow",
                        "允许导入读音不确定的词条",
                        Ghost,
                        enabled,
                        cx.listener(|s, _, _, cx| {
                            s.ambiguous = !s.ambiguous;
                            cx.notify()
                        }),
                    )
                    .justify_start()
                    .role(Role::CheckBox)
                    .aria_toggled(if self.ambiguous {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .child(icon(if self.ambiguous {
                        "\u{e73d}"
                    } else {
                        "\u{e739}"
                    })),
                )
            });
        Some(
            modal(p, "导入预览").child(details).child(
                toolbar()
                    .justify_end()
                    .child(button(
                        p,
                        "cancel",
                        "取消",
                        Standard,
                        enabled,
                        cx.listener(|s, _, w, cx| s.cancel(w, cx)),
                    ))
                    .child(button(
                        p,
                        "accept",
                        "确认并暂存",
                        Primary,
                        enabled,
                        cx.listener(move |s, _, _, cx| {
                            s.submit(
                                Command::AcceptImport {
                                    token,
                                    policy: s.policy,
                                    allow_ambiguous: s.ambiguous,
                                },
                                cx,
                            );
                        }),
                    )),
            ),
        )
    }
}
