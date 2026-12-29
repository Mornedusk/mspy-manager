use super::*;

pub(super) const MAX_PHRASE_LEN: usize = 500;

pub(super) fn validate(code: &str, text: &str, rank: u16) -> Result<Phrase, &'static str> {
    let code = code.trim().to_ascii_lowercase();
    if code.is_empty()
        || code.len() > 64
        || !code.bytes().all(|b| b.is_ascii_lowercase())
        || code.starts_with(['u', 'v'])
    {
        return Err("输入码限 1–64 个英文字母，不能以 u 或 v 开头。");
    }
    if text.is_empty() || text.contains('\0') || text.encode_utf16().count() > MAX_PHRASE_LEN {
        return Err("短语须为 1–500 个字符，不能包含空字符。");
    }
    if !(1..=9).contains(&rank) {
        return Err("候选位应为 1 到 9。");
    }
    Ok(Phrase {
        code,
        text: text.to_owned(),
        rank,
    })
}
impl Shell {
    pub(super) fn phrases(&self, v: &ViewData, cx: &Context<Self>) -> Div {
        let p = self.p;
        let write = writable(v, Slot::Udp);
        let ready = !self.busy(cx);
        let mut body = page_body().child(
            toolbar()
                .child(field(&self.fields[QUERY]))
                .child(
                    button(
                        p,
                        "conflicts",
                        "只看冲突",
                        if self.conflicts { Primary } else { Ghost },
                        true,
                        cx.listener(|s, _, _, cx| {
                            s.conflicts = !s.conflicts;
                            s.filter(cx);
                            cx.notify()
                        }),
                    )
                    .aria_selected(self.conflicts),
                )
                .child(
                    button(
                        p,
                        "new",
                        "＋ 新建短语",
                        Standard,
                        write && ready,
                        cx.listener(|s, _, w, cx| s.edit_phrase(None, w, cx)),
                    )
                    .aria_keyshortcuts("Control+N"),
                )
                .child(button(
                    p,
                    "import",
                    "导入",
                    Standard,
                    write && ready,
                    cx.listener(|s, _, w, cx| s.choose(Dialog::ImportPhrases, None, w, cx)),
                ))
                .child(button(
                    p,
                    "export",
                    "导出  ﹀",
                    Standard,
                    ready && !v.phrases.is_empty(),
                    cx.listener(|s, _, w, cx| s.present(Panel::Export(ExportKind::Phrases), w, cx)),
                )),
        );
        if !write {
            body = body.child(info(
                p,
                format!("短语只读 · {}", reason(v, Slot::Udp)),
                true,
            ))
        }
        let rows = v.phrases.clone();
        let list =
            uniform_list(
                "phrases",
                self.search.count,
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let item = &rows[s.search.index(i)];
                            let id = item.id;
                            let value = item.phrase.clone();
                            let selected = s.selected_id == Some(id);
                            let row_group: SharedString = format!("phrase-{i}").into();
                            list_row(p, i, selected)
                                .group(row_group.clone())
                                .cursor_pointer()
                                .child(
                                    div()
                                        .w(px(106.))
                                        .truncate()
                                        .child(
                                            div()
                                                .px(px(8.))
                                                .rounded(px(4.))
                                                .bg(p.selected)
                                                .truncate()
                                                .child(value.code.clone()),
                                        )
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if p.hc { p.text } else { p.accent }),
                                )
                                .child(
                                    row()
                                        .w(px(24.))
                                        .h(px(22.))
                                        .rounded(px(4.))
                                        .bg(p.hover)
                                        .justify_center()
                                        .child(value.rank.to_string()),
                                )
                                .child(
                                    grow()
                                        .truncate()
                                        .child(value.text.replace(['\r', '\n'], " ")),
                                )
                                .when(item.conflict, |r| r.child(badge(p, p.warning, "冲突")))
                                .when(write, |r| {
                                    let phrase = value.clone();
                                    r.child(
                                        row()
                                            .gap(px(4.))
                                            .child(
                                                button(
                                                    p,
                                                    "edit",
                                                    "编辑",
                                                    Ghost,
                                                    ready,
                                                    cx.listener(move |s, _, w, cx| {
                                                        s.edit_phrase(
                                                            Some((id, phrase.clone())),
                                                            w,
                                                            cx,
                                                        )
                                                    }),
                                                )
                                                .px(px(8.))
                                                .when(!selected, |b| {
                                                    let g = row_group.clone();
                                                    b.opacity(0.)
                                                        .group_hover(g, |b| b.opacity(1.))
                                                        .focus(|b| b.opacity(1.))
                                                }),
                                            )
                                            .child(
                                                button(
                                                    p,
                                                    "delete",
                                                    "删除",
                                                    Danger,
                                                    ready,
                                                    cx.listener(move |s, _, w, cx| {
                                                        s.present(
                                                            Panel::Confirm(Confirm::Delete(id)),
                                                            w,
                                                            cx,
                                                        )
                                                    }),
                                                )
                                                .px(px(8.))
                                                .when(!selected, |b| {
                                                    let g = row_group.clone();
                                                    b.opacity(0.)
                                                        .group_hover(g, |b| b.opacity(1.))
                                                        .focus(|b| b.opacity(1.))
                                                }),
                                            ),
                                    )
                                })
                                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                    s.select(i, w, cx);
                                    if e.click_count() == 2 && write && ready {
                                        s.edit_phrase(Some((id, value.clone())), w, cx)
                                    }
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full();
        body.child(
            toolbar()
                .px(px(12.))
                .child(caption(p, "输入码").w(px(110.)))
                .child(caption(p, "位次"))
                .child(caption(p, "短语内容"))
                .child(grow())
                .child(caption(p, format!("{} 条", self.search.count))),
        )
        .child(self.list("暂无匹配的短语，可新建或导入短语。", list))
    }
    pub(super) fn draft_dirty(&self, cx: &App) -> bool {
        self.draft.as_ref().is_some_and(|d| {
            d.original.code != self.value(CODE, cx)
                || d.original.text != self.value(TEXT, cx)
                || d.original.rank != self.rank
        })
    }
    pub(super) fn edit_phrase(
        &mut self,
        item: Option<(RowId, Phrase)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_dirty(cx) {
            self.present(Panel::Confirm(Confirm::NewDraft), w, cx);
            return;
        }
        if !self.data(cx).is_some_and(|v| writable(&v, Slot::Udp)) {
            self.driver.update(cx, |d, cx| {
                d.banner = Some(("自定义短语目前为只读。".into(), true));
                cx.notify()
            });
            return;
        }
        if self.page != Page::Phrases {
            self.navigate(Page::Phrases, w, cx)
        }
        if self.draft.is_none() {
            self.restore = w.focused(cx)
        }
        let (id, original) = item.map_or(
            (
                None,
                Phrase {
                    code: String::new(),
                    text: String::new(),
                    rank: 1,
                },
            ),
            |(id, v)| (Some(id), v),
        );
        self.set(CODE, &original.code, w, cx);
        self.set(TEXT, &original.text, w, cx);
        self.rank = original.rank;
        self.draft = Some(Draft { id, original });
        self.error = None;
        self.focus(CODE, w, cx);
        cx.notify();
    }
    pub(super) fn save_phrase(&mut self, apply: bool, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else { return };
        let id = draft.id;
        if self.fields[CODE].read(cx).composing() || self.fields[TEXT].read(cx).composing() {
            return;
        }
        match validate(self.value(CODE, cx), self.value(TEXT, cx), self.rank) {
            Ok(value) => self.apply_after = self.submit(Command::PutPhrase { id, value }, cx),
            Err(msg) => self.error = Some(msg.into()),
        }
        self.apply_after &= apply;
        cx.notify()
    }
    pub(super) fn editor(&self, d: &Draft, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let ready = !self.busy(cx);
        let validation = validate(self.value(CODE, cx), self.value(TEXT, cx), self.rank);
        drawer(p)
            .child(heading(if d.id.is_some() {
                "编辑短语"
            } else {
                "新建短语"
            }))
            .child(
                col()
                    .gap(px(6.))
                    .child("输入码")
                    .child(self.fields[CODE].clone())
                    .child(caption(p, "使用英文字母，首字母不能是 u 或 v。")),
            )
            .child(
                col()
                    .gap(px(6.))
                    .child("候选位")
                    .child(row().justify_between().children((1..=9).map(|rank| {
                        button(
                            p,
                            ("rank", rank as usize),
                            rank.to_string(),
                            if self.rank == rank { Primary } else { Standard },
                            ready,
                            cx.listener(move |s, _, _, cx| {
                                s.rank = rank;
                                s.error = None;
                                cx.notify()
                            }),
                        )
                        .w(px(31.))
                        .px_0()
                    }))),
            )
            .child(
                col()
                    .gap(px(6.))
                    .child(toolbar().child("短语内容").child(grow()).child(caption(
                        p,
                        format!(
                            "{} / {MAX_PHRASE_LEN}",
                            self.value(TEXT, cx).encode_utf16().count()
                        ),
                    )))
                    .child(self.fields[TEXT].clone())
                    .when(self.value(TEXT, cx).encode_utf16().count() > 64, |c| {
                        c.child(caption(
                            p,
                            "超过 64 字时微软拼音引擎可正常输出，仅 Windows 原生设置页会截断显示。",
                        ))
                    }),
            )
            .when(self.draft_dirty(cx) && self.error.is_none(), |m| {
                m.when_some(validation.err(), |m, err| {
                    m.child(caption(p, err).text_color(p.error))
                })
            })
            .child(caption(
                p,
                "保存后可继续编辑其他条目。Ctrl+S 会保存并应用全部暂存更改。",
            ))
            .child(
                toolbar()
                    .when_some(d.id, |b, id| {
                        b.child(button(
                            p,
                            "remove",
                            "删除",
                            Danger,
                            ready,
                            cx.listener(move |s, _, w, cx| {
                                s.present(Panel::Confirm(Confirm::Delete(id)), w, cx)
                            }),
                        ))
                    })
                    .child(grow())
                    .child(button(
                        p,
                        "cancel",
                        "取消",
                        Standard,
                        ready,
                        cx.listener(|s, _, w, cx| s.cancel(w, cx)),
                    ))
                    .child(button(
                        p,
                        "save",
                        "保存并暂存",
                        Primary,
                        ready,
                        cx.listener(|s, _, _, cx| s.save_phrase(false, cx)),
                    )),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn udp_limits_preserve_phrase_text() {
        assert_eq!(
            validate(" AbC ", "  中文 ", 1).unwrap(),
            Phrase {
                code: "abc".into(),
                text: "  中文 ".into(),
                rank: 1
            }
        );
        assert!(validate("vabc", "字", 1).is_err());
        assert!(validate("x", "第一段\n\n第二段", 1).is_ok());
        assert!(validate("x", &"🚀".repeat(251), 1).is_err());
        assert!(validate("x", &"🚀".repeat(250), 9).is_ok());
        assert!(validate("x", "字", 0).is_err())
    }
}
