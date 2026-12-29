use super::*;
use raw_window_handle::HasWindowHandle;

impl ExportKind {
    fn formats(self) -> &'static [(&'static str, Dialog, Format)] {
        match self {
            Self::Phrases => &[
                ("微软拼音  ·  .dat", Dialog::ExportDat, Format::MsDat),
                ("搜狗短语  ·  TXT", Dialog::ExportSogou, Format::SogouText),
                ("Rime  ·  TSV", Dialog::ExportRime, Format::Rime),
                ("纯文本  ·  TXT", Dialog::ExportText, Format::Text),
            ],
            Self::Udl => &[
                ("微软拼音词库  ·  .dat", Dialog::ExportUdlDat, Format::MsDat),
                ("Rime 词库  ·  .tsv", Dialog::ExportUdlRime, Format::Rime),
                ("纯文本词表  ·  .txt", Dialog::ExportUdlText, Format::Text),
            ],
        }
    }
    fn command(self, dialog: Dialog, path: PathBuf) -> Option<Command> {
        let &(_, _, format) = self.formats().iter().find(|(_, d, _)| *d == dialog)?;
        Some(match self {
            Self::Phrases => Command::ExportPhrases {
                path,
                format,
                selection: None,
            },
            Self::Udl => Command::ExportUdl { path, format },
        })
    }
}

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
                            Dialog::ImportPhrases if update.is_some() => {
                                matches!(s.panel, Some(Panel::Groups))
                            }
                            Dialog::ImportPack
                            | Dialog::ImportPhrases
                            | Dialog::ImportBundle
                            | Dialog::ExportBundle => s.panel.is_none(),
                            _ => matches!(s.panel, Some(Panel::Export(_))),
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
    pub(super) fn picked(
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
                Dialog::ImportPhrases | Dialog::ImportPack => {
                    if let Some(id) = update {
                        self.preview(path, Target::UpdatePack(id), cx)
                    } else {
                        let kind = if dialog == Dialog::ImportPhrases {
                            PartitionKind::Phrase
                        } else {
                            PartitionKind::Dict
                        };
                        let name = path
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        self.start_name(Panel::Name(kind, path), &name, w, cx);
                    }
                }
                Dialog::ExportBundle => {
                    self.submit(Command::ExportBundle { path }, cx);
                }
                Dialog::ImportBundle => {
                    self.submit(Command::ImportBundle { path }, cx);
                }
                _ => {
                    if let Some(Panel::Export(kind)) = self.panel
                        && let Some(command) = kind.command(dialog, path)
                    {
                        self.submit(command, cx);
                    }
                }
            },
        }
        cx.notify()
    }
    fn preview(&mut self, path: PathBuf, target: Target, cx: &mut Context<Self>) {
        let request = ImportRequest {
            path,
            target,
            format: Format::Auto,
        };
        self.import_file = Some(request.clone());
        self.submit(Command::PreviewImport(request), cx);
    }
    pub(super) fn start_name(
        &mut self,
        panel: Panel,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.present(panel, w, cx);
        self.set(NAME, name, w, cx);
        self.fields[NAME].update(cx, |f, cx| f.select_all(w, cx));
    }
    pub(super) fn submit_name(&mut self, cx: &mut Context<Self>) {
        let name = self.value(NAME, cx).trim().to_owned();
        if self.fields[NAME].read(cx).composing() || self.busy(cx) {
            return;
        }
        if name.is_empty() || name.chars().count() > 256 {
            self.error = Some("名称须为 1–256 个字符。".into());
            cx.notify();
            return;
        }
        let command = match &self.panel {
            Some(Panel::Name(kind, path)) => {
                let target = match kind {
                    PartitionKind::Phrase => Target::NewPhraseGroup(name),
                    PartitionKind::Dict => Target::NewPack(name),
                };
                return self.preview(path.clone(), target, cx);
            }
            Some(Panel::Rename(id)) => Command::RenamePartition { id: *id, name },
            Some(Panel::NewPartition(kind)) => Command::CreatePartition { kind: *kind, name },
            Some(Panel::Groups) => Command::CreatePartition {
                kind: PartitionKind::Phrase,
                name,
            },
            _ => return,
        };
        self.submit(command, cx);
    }
    pub(super) fn name_panel(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let enabled = !self.busy(cx);
        let (title, action) = match self.panel {
            Some(Panel::Name(PartitionKind::Phrase, _)) => ("导入新短语分组", "预览短语"),
            Some(Panel::Name(PartitionKind::Dict, _)) => ("导入新词库", "预览词条"),
            Some(Panel::NewPartition(PartitionKind::Phrase)) => ("新建短语分组", "新建"),
            Some(Panel::NewPartition(PartitionKind::Dict)) => ("新建词库", "新建"),
            _ => ("重命名", "保存"),
        };
        modal(p, title)
            .when_some(self.import_path(), |panel, path| {
                panel.child(caption(p, path).truncate())
            })
            .child("名称")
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
                        "submit-name",
                        action,
                        Primary,
                        enabled && !self.value(NAME, cx).trim().is_empty(),
                        cx.listener(|s, _, _, cx| s.submit_name(cx)),
                    )),
            )
    }
    fn import_path(&self) -> Option<String> {
        match &self.panel {
            Some(Panel::Name(_, path)) => Some(path.display().to_string()),
            _ => None,
        }
    }
    pub(super) fn export_panel(&self, kind: ExportKind, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let enabled = !self.busy(cx);
        let (title, description) = match kind {
            ExportKind::Phrases => (
                "导出合并短语",
                "导出已启用分组中的合并短语。完整保留分组请在设置中导出迁移包。",
            ),
            ExportKind::Udl => ("导出词库", "选择文件格式，导出当前微软拼音用户词库。"),
        };
        modal(p, title)
            .child(caption(p, description))
            .children(kind.formats().iter().map(|&(label, dialog, _)| {
                button(
                    p,
                    label,
                    label,
                    Standard,
                    enabled,
                    cx.listener(move |s, _, w, cx| s.choose(dialog, None, w, cx)),
                )
                .justify_start()
            }))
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
        let file = self.import_file.as_ref().map_or(String::new(), |req| {
            format!("{}  ·  自动识别格式", req.path.display())
        });
        let target = self.import_file.as_ref().map(|req| &req.target);
        let destination = match target {
            Some(Target::UpdatePack(id)) => self.data(cx).and_then(|v| {
                v.phrase_groups
                    .iter()
                    .chain(v.packs.iter())
                    .find(|p| p.id == *id)
                    .map(|p| {
                        info(
                            self.p,
                            format!("确认导入将替换「{}」中的全部 {} 条内容。", p.name, p.words),
                            true,
                        )
                    })
            }),
            Some(Target::NewPhraseGroup(name)) => {
                Some(caption(p, format!("新建短语分组「{name}」")))
            }
            Some(Target::NewPack(name)) => Some(caption(p, format!("新建词库「{name}」"))),
            _ => None,
        };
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
            .children(destination)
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
                            caption(p, "文件内输入码和候选位相同时，保留最后一条。")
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
                        if matches!(target, Some(Target::UpdatePack(_))) {
                            "确认替换"
                        } else {
                            "确认导入"
                        },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn export_dialogs_only_dispatch_for_their_own_panel() {
        let path = PathBuf::from("out");
        for (dialog, expected) in [
            (Dialog::ExportUdlDat, Format::MsDat),
            (Dialog::ExportUdlRime, Format::Rime),
            (Dialog::ExportUdlText, Format::Text),
        ] {
            assert!(matches!(
                ExportKind::Udl.command(dialog, path.clone()),
                Some(Command::ExportUdl { format, .. }) if format == expected
            ));
            assert!(ExportKind::Phrases.command(dialog, path.clone()).is_none());
        }
        for (dialog, expected) in [
            (Dialog::ExportDat, Format::MsDat),
            (Dialog::ExportSogou, Format::SogouText),
            (Dialog::ExportRime, Format::Rime),
            (Dialog::ExportText, Format::Text),
        ] {
            assert!(matches!(
                ExportKind::Phrases.command(dialog, path.clone()),
                Some(Command::ExportPhrases { format, selection: None, .. }) if format == expected
            ));
            assert!(ExportKind::Udl.command(dialog, path.clone()).is_none());
        }
    }
}
