use super::*;

fn word_command(
    pack: PackId,
    id: Option<RowId>,
    text: &str,
    code: &str,
    weight: &str,
) -> Result<Command, &'static str> {
    let text = text.trim();
    if !(2..=12).contains(&text.chars().count()) {
        return Err("词条须为 2–12 个汉字。");
    }
    let code = code.trim();
    let weight = weight.trim();
    Ok(Command::PutWord {
        pack,
        id,
        text: text.to_owned(),
        code: (!code.is_empty()).then(|| code.to_owned()),
        weight: if weight.is_empty() {
            None
        } else {
            Some(
                weight
                    .parse()
                    .map_err(|_| "权重须为 0–4294967295 的整数，或留空。")?,
            )
        },
    })
}

impl Shell {
    pub(super) fn back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Page::Packs, w, cx);
    }
    pub(super) fn clear_word(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editing_word = None;
        self.error = None;
        for index in [WORD, PINYIN, WEIGHT] {
            self.set(index, "", w, cx);
        }
        cx.notify();
    }
    pub(super) fn edit_word(&mut self, item: &WordRow, w: &mut Window, cx: &mut Context<Self>) {
        self.editing_word = Some(item.id);
        self.set(WORD, &item.word.text, w, cx);
        self.set(PINYIN, &item.word.syllables.join(" "), w, cx);
        self.set(
            WEIGHT,
            &item.word.weight.map(|n| n.to_string()).unwrap_or_default(),
            w,
            cx,
        );
        self.fields[WORD].update(cx, |f, cx| f.select_all(w, cx));
        cx.notify();
    }
    pub(super) fn save_word(&mut self, cx: &mut Context<Self>) {
        let Some((pack, _)) = &self.driver.read(cx).words else {
            return;
        };
        if [WORD, PINYIN, WEIGHT]
            .iter()
            .any(|&i| self.fields[i].read(cx).composing())
        {
            return;
        }
        match word_command(
            *pack,
            self.editing_word,
            self.value(WORD, cx),
            self.value(PINYIN, cx),
            self.value(WEIGHT, cx),
        ) {
            Ok(cmd) => {
                self.submit(cmd, cx);
            }
            Err(e) => {
                self.error = Some(e.into());
                cx.notify();
            }
        }
    }
    fn word_browser(&self, pack: &Pack, rows: Arc<[WordRow]>, cx: &Context<Self>) -> Div {
        let p = self.p;
        let ready = !self.busy(cx);
        let editing = self.editing_word.is_some();
        let id = pack.id;
        let list = uniform_list(
            "words",
            self.search.count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let index = s.search.index(i);
                        let item = &rows[index];
                        let word = &item.word;
                        let entries = rows.clone();
                        let row_id = item.id;
                        let selected = s.selected == Some(i) || s.editing_word == Some(row_id);
                        let group: SharedString = format!("word-{i}").into();
                        list_row(p, i, selected)
                            .group(group.clone())
                            .cursor_pointer()
                            .child(grow().truncate().child(word.text.clone()))
                            .child(
                                grow()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(word.syllables.join(" ")),
                            )
                            .child(
                                caption(p, word.weight.map_or("—".into(), |n| n.to_string()))
                                    .w(px(80.))
                                    .text_right(),
                            )
                            .child(
                                row()
                                    .w(px(100.))
                                    .gap(px(4.))
                                    .justify_end()
                                    .child(row_action(
                                        button(
                                            p,
                                            "edit",
                                            "编辑",
                                            Ghost,
                                            ready,
                                            cx.listener(move |s, _, w, cx| {
                                                s.edit_word(&entries[index], w, cx);
                                            }),
                                        ),
                                        &group,
                                        selected,
                                    ))
                                    .child(row_action(
                                        button(
                                            p,
                                            "delete",
                                            "删除",
                                            Danger,
                                            ready,
                                            cx.listener(move |s, _, _, cx| {
                                                s.submit(
                                                    Command::DeleteWords {
                                                        pack: id,
                                                        ids: vec![row_id],
                                                    },
                                                    cx,
                                                );
                                            }),
                                        ),
                                        &group,
                                        selected,
                                    )),
                            )
                            .on_click(cx.listener(move |s, _, w, cx| s.select(i, w, cx)))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let form = toolbar()
            .child(field(&self.fields[WORD]))
            .child(field(&self.fields[PINYIN]))
            .child(div().w(px(116.)).child(self.fields[WEIGHT].clone()))
            .when(editing, |r| {
                r.child(button(
                    p,
                    "cancel",
                    "取消",
                    Ghost,
                    ready,
                    cx.listener(|s, _, w, cx| s.clear_word(w, cx)),
                ))
            })
            .child(button(
                p,
                "save-word",
                if editing {
                    "保存修改"
                } else {
                    "＋ 添加词条"
                },
                Primary,
                ready,
                cx.listener(|s, _, _, cx| s.save_word(cx)),
            ));
        page_body()
            .child(
                toolbar()
                    .child(button(
                        p,
                        "back",
                        "‹ 返回",
                        Standard,
                        ready,
                        cx.listener(|s, _, w, cx| s.back(w, cx)),
                    ))
                    .child(
                        grow()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(pack.name.clone()),
                    )
                    .child(badge(p, p.muted, pack.source.label()))
                    .when(!pack.enabled, |r| r.child(caption(p, "已停用")))
                    .child(caption(
                        p,
                        format!("{} / {} 词", self.search.count, pack.words),
                    ))
                    .child(field(&self.fields[QUERY])),
            )
            .child(
                card(p)
                    .p(px(12.))
                    .child(form)
                    .when_some(self.error.as_ref(), |c, e| {
                        c.child(caption(p, e.clone()).text_color(p.error))
                    }),
            )
            .child(
                toolbar()
                    .px(px(12.))
                    .gap(px(12.))
                    .child(grow().child(caption(p, "词条")))
                    .child(grow().child(caption(p, "拼音")))
                    .child(caption(p, "权重").w(px(80.)).text_right())
                    .child(div().w(px(100.))),
            )
            .child(self.list("没有匹配的词条，可在上方添加。", list))
    }
    pub(super) fn packs(&self, v: &ViewData, cx: &Context<Self>) -> Div {
        let p = self.p;
        let d = self.driver.read(cx);
        if let Some((id, rows)) = &d.words
            && let Some(pack) = v.packs.iter().find(|x| x.id == *id)
        {
            return self.word_browser(pack, rows.clone(), cx);
        }
        let ready = !d.busy();
        let list = col()
            .id("packs")
            .flex_1()
            .min_h_0()
            .gap(px(10.))
            .overflow_y_scroll()
            .children(v.packs.iter().enumerate().map(|(i, pack)| {
                let id = pack.id;
                card(p)
                    .id(("pack", id.0 as usize))
                    .child(
                        toolbar()
                            .child(icon("\u{e8f1}").text_color(p.accent))
                            .child(
                                grow()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(pack.name.clone()),
                            )
                            .child(badge(
                                p,
                                if pack.enabled { p.accent } else { p.muted },
                                pack.source.label(),
                            ))
                            .child(caption(
                                p,
                                if pack.enabled {
                                    "已启用"
                                } else {
                                    "已停用"
                                },
                            ))
                            .child(partitions::priority_badge(p, i))
                            .child(self.priorities(pack, i, v.packs.len(), cx)),
                    )
                    .child(
                        toolbar()
                            .flex_wrap()
                            .child(grow().child(caption(
                                p,
                                format!(
                                    "共 {} 词  ·  独有贡献 {} 词  ·  版本 {}",
                                    pack.words, pack.contributed, pack.revision
                                ),
                            )))
                            .child(button(
                                p,
                                "browse",
                                "浏览与编辑",
                                Standard,
                                ready,
                                cx.listener(move |s, _, _, cx| {
                                    s.submit(Command::BrowsePack(id), cx);
                                }),
                            ))
                            .child(self.partition_actions(pack, cx)),
                    )
            }))
            .when(v.packs.is_empty(), |list| {
                list.child(
                    card(p)
                        .py(px(36.))
                        .items_center()
                        .child(icon("\u{e8f1}"))
                        .child(heading("还没有词库包"))
                        .child(caption(p, "新建词库后可逐条添加，也可以从本地文件导入。")),
                )
            });
        page_body()
            .child(
                toolbar()
                    .child(grow().child(caption(
                        p,
                        format!(
                            "已启用 {} / {} 个词库",
                            v.packs.iter().filter(|p| p.enabled).count(),
                            v.packs.len()
                        ),
                    )))
                    .child(button(
                        p,
                        "new-pack",
                        "＋ 新建词库",
                        Primary,
                        ready,
                        cx.listener(|s, _, w, cx| {
                            s.start_name(Panel::NewPartition(PartitionKind::Dict), "", w, cx)
                        }),
                    ))
                    .child(button(
                        p,
                        "import-pack",
                        "＋ 导入外部词库",
                        Standard,
                        ready,
                        cx.listener(|s, _, w, cx| s.choose(Dialog::ImportPack, None, w, cx)),
                    ))
                    .child(button(
                        p,
                        "export-udl",
                        "导出词库  ﹀",
                        Standard,
                        ready && readable(v, Slot::Udl),
                        cx.listener(|s, _, w, cx| s.present(Panel::Export(ExportKind::Udl), w, cx)),
                    )),
            )
            .when(!writable(v, Slot::Udl), |b| {
                b.child(info(
                    p,
                    format!(
                        "仅可编辑本地词库，无法同步到输入法 · {}",
                        reason(v, Slot::Udl)
                    ),
                    true,
                ))
            })
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn word_form_preserves_row_identity_and_optional_fields() {
        let pack = PackId(1);
        assert!(
            matches!(word_command(pack,None," 拼音 ","  ",""), Ok(Command::PutWord { text, id:None, code:None, weight:None, .. }) if text == "拼音")
        );
        assert!(
            matches!(word_command(pack,Some(RowId(42)),"拼音"," pin yin ","0"), Ok(Command::PutWord { id:Some(RowId(42)), code:Some(code),weight:Some(0), .. }) if code == "pin yin")
        );
        for weight in ["-1", "4294967296", "1.0", "词"] {
            assert!(word_command(pack, None, "拼音", "", weight).is_err());
        }
        for text in ["", "词", &"词".repeat(13)] {
            assert!(word_command(pack, None, text, "", "").is_err());
        }
    }
}
