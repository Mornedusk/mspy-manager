use super::*;
impl Shell {
    pub(super) fn back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.driver.update(cx, |d, _| d.words = None);
        self.navigate(Page::Packs, w, cx);
    }
    pub(super) fn packs(&self, v: &ViewData, cx: &Context<Self>) -> Div {
        let p = self.p;
        let d = self.driver.read(cx);
        if let Some((pack, rows)) = &d.words {
            let name = v
                .packs
                .iter()
                .find(|x| x.id == *pack)
                .map_or("浏览词条", |p| p.name.as_str())
                .to_owned();
            let words = rows.clone();
            let list = uniform_list(
                "words",
                self.search.count,
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let word = &words[s.search.index(i)];
                            list_row(p, i, s.selected == Some(i))
                                .child(grow().truncate().child(word.text.clone()))
                                .child(
                                    grow()
                                        .truncate()
                                        .text_color(p.muted)
                                        .child(word.syllables.join(" ")),
                                )
                                .child(
                                    caption(p, word.weight.map_or("—".into(), |n| n.to_string()))
                                        .w(px(72.))
                                        .text_right(),
                                )
                                .on_click(cx.listener(move |s, _, w, cx| s.select(i, w, cx)))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full();
            return page_body()
                .child(
                    toolbar()
                        .child(button(
                            p,
                            "back",
                            "‹  返回",
                            Standard,
                            true,
                            cx.listener(|s, _, w, cx| s.back(w, cx)),
                        ))
                        .child(grow().truncate().child(name))
                        .child(caption(p, format!("{} 条", self.search.count)))
                        .child(field(&self.fields[QUERY])),
                )
                .child(
                    toolbar()
                        .px(px(12.))
                        .child(grow().child("词条"))
                        .child(grow().child("拼音"))
                        .child(caption(p, "权重").w(px(72.)).text_right()),
                )
                .child(self.list("未找到匹配的词条", list));
        }
        let ready = !d.busy();
        let write = writable(v, Slot::Udl);
        let mut list = col()
            .id("packs")
            .flex_1()
            .min_h_0()
            .gap(px(10.))
            .overflow_y_scroll();
        for pack in v.packs.iter() {
            let id = pack.id;
            let enabled = pack.enabled;
            list = list.child(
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
                            .child(caption(p, if enabled { "已启用" } else { "已停用" }))
                            .child(toggle(
                                p,
                                "enable",
                                format!("启用 {}", pack.name),
                                enabled,
                                write && ready,
                                cx.listener(move |s, _, _, cx| {
                                    s.submit(
                                        Command::EnablePack {
                                            id,
                                            enabled: !enabled,
                                        },
                                        cx,
                                    );
                                }),
                            )),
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
                                "浏览词条",
                                Standard,
                                ready,
                                cx.listener(move |s, _, _, cx| {
                                    s.submit(Command::BrowsePack(id), cx);
                                }),
                            ))
                            .child(button(
                                p,
                                "update",
                                "更新词库",
                                Standard,
                                write && ready,
                                cx.listener(move |s, _, w, cx| {
                                    s.choose(Dialog::ImportPack, Some(id), w, cx)
                                }),
                            ))
                            .child(button(
                                p,
                                "uninstall",
                                "卸载",
                                Danger,
                                write && ready,
                                cx.listener(move |s, _, w, cx| {
                                    s.present(Panel::Confirm(Confirm::Uninstall(id)), w, cx)
                                }),
                            )),
                    ),
            );
        }
        if v.packs.is_empty() {
            list = list.child(
                card(p)
                    .py(px(36.))
                    .items_center()
                    .child(icon("\u{e8f1}"))
                    .child(heading("还没有词库包"))
                    .child(caption(p, "选择本地词库文件，预览词条后再决定是否导入。")),
            )
        }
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
                        "export-udl",
                        "导出词库  ﹀",
                        Standard,
                        ready && readable(v, Slot::Udl),
                        cx.listener(|s, _, w, cx| s.present(Panel::Export(ExportKind::Udl), w, cx)),
                    ))
                    .child(button(
                        p,
                        "import-pack",
                        "＋ 导入新词库",
                        Primary,
                        write && ready,
                        cx.listener(|s, _, w, cx| s.choose(Dialog::ImportPack, None, w, cx)),
                    )),
            )
            .when(!write, |b| {
                b.child(info(
                    p,
                    format!("词库只读 · {}", reason(v, Slot::Udl)),
                    true,
                ))
            })
            .child(list)
    }
}
