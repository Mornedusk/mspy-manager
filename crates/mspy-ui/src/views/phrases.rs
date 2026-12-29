use super::*;
use mspy_core::PhraseRow;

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
                        ready,
                        cx.listener(|s, _, w, cx| s.edit_phrase(None, w, cx)),
                    )
                    .aria_keyshortcuts("Control+N"),
                )
                .child(button(
                    p,
                    "import",
                    "导入",
                    Standard,
                    ready,
                    cx.listener(|s, _, w, cx| s.choose(Dialog::ImportPhrases, None, w, cx)),
                ))
                .child(button(
                    p,
                    "export",
                    "导出  ﹀",
                    Standard,
                    ready && readable(v, Slot::Udp) && !v.phrases.is_empty(),
                    cx.listener(|s, _, w, cx| s.present(Panel::Export(ExportKind::Phrases), w, cx)),
                )),
        );
        body = body.child(
            toolbar()
                .items_start()
                .child(self.group_chips(v, None, cx).flex_1().min_w_0())
                .child(button(
                    p,
                    "groups",
                    "管理分组",
                    Standard,
                    ready,
                    cx.listener(|s, _, w, cx| {
                        s.start_name(Panel::Groups, "", w, cx);
                    }),
                )),
        );
        if !write {
            body = body.child(info(
                p,
                format!(
                    "仅可编辑本地短语，无法同步到输入法 · {}",
                    reason(v, Slot::Udp)
                ),
                true,
            ))
        }
        let rows = v.phrases.clone();
        let list = uniform_list(
            "phrases",
            self.search.count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let index = s.search.index(i);
                        let item = &rows[index];
                        let id = item.id;
                        let value = &item.phrase;
                        let entries = rows.clone();
                        let open = move |s: &mut Shell, w: &mut Window, cx: &mut Context<Shell>| {
                            s.edit_phrase(Some(&entries[index]), w, cx)
                        };
                        let edit = open.clone();
                        let selected = s.selected_id == Some(id);
                        let row_group: SharedString = format!("phrase-{i}").into();
                        list_row(p, i, selected)
                            .group(row_group.clone())
                            .when(!item.enabled && !p.hc, |r| r.opacity(0.68))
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
                            .when(s.group_filter.is_none(), |r| {
                                r.child(
                                    caption(p, item.group_name.clone())
                                        .truncate()
                                        .max_w(px(120.))
                                        .rounded_full()
                                        .bg(p.hover)
                                        .px(px(8.))
                                        .py(px(3.)),
                                )
                            })
                            .when(item.conflict, |r| r.child(badge(p, p.warning, "冲突")))
                            .child(
                                row()
                                    .gap(px(4.))
                                    .child(row_action(
                                        button(
                                            p,
                                            "edit",
                                            "编辑",
                                            Ghost,
                                            ready,
                                            cx.listener(move |s, _, w, cx| edit(s, w, cx)),
                                        ),
                                        &row_group,
                                        selected,
                                    ))
                                    .child(row_action(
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
                                        ),
                                        &row_group,
                                        selected,
                                    )),
                            )
                            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                s.select(i, w, cx);
                                if e.click_count() == 2 && ready {
                                    open(s, w, cx)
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
            d.group != d.original_group
                || d.original.code != self.value(CODE, cx)
                || d.original.text != self.value(TEXT, cx)
                || d.original.rank != self.rank
        })
    }
    pub(super) fn edit_phrase(
        &mut self,
        item: Option<&PhraseRow>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_dirty(cx) {
            self.present(Panel::Confirm(Confirm::NewDraft), w, cx);
            return;
        }
        let Some(v) = self.data(cx) else { return };
        let Some(group) = item
            .map(|r| r.group_id)
            .or(self.group_filter)
            .or_else(|| v.phrase_groups.iter().find(|g| g.builtin).map(|g| g.id))
        else {
            return;
        };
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
            |row| (Some(row.id), row.phrase.clone()),
        );
        self.set(CODE, &original.code, w, cx);
        self.set(TEXT, &original.text, w, cx);
        self.rank = original.rank;
        self.draft = Some(Draft {
            id,
            original,
            group,
            original_group: group,
        });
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
            Ok(value) => {
                self.apply_after = self.submit(
                    Command::PutPhrase {
                        id,
                        group: Some(draft.group),
                        value,
                    },
                    cx,
                )
            }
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
            .when_some(self.data(cx), |panel, v| {
                panel.child(
                    col()
                        .flex_shrink_0()
                        .gap(px(6.))
                        .child("所属分组")
                        .child(self.group_chips(&v, Some(d), cx)),
                )
            })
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
                            "超过 64 字时，Windows 设置页可能只显示部分内容。",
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
                "回车换行，可保留空行。Ctrl+S 保存并应用全部更改。",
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
                        "保存到本地",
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
