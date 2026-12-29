use super::*;

fn create(r: &mut Rig, kind: PartitionKind, name: &str) -> PackId {
    let v = r
        .run(Command::CreatePartition {
            kind,
            name: name.into(),
        })
        .view;
    let list = match kind {
        PartitionKind::Phrase => &v.phrase_groups,
        PartitionKind::Dict => &v.packs,
    };
    list.last().unwrap().id
}
fn words(r: &mut Rig, id: PackId) -> Arc<[WordRow]> {
    let Detail::Words { pack, rows } = r.run(Command::BrowsePack(id)).detail else {
        panic!()
    };
    assert_eq!(id, pack);
    rows
}

#[test]
fn schema_and_partition_lifecycle() {
    let mut r = Rig::new(&[]);
    let v = r.run(Command::Load).view;
    let builtin = &v.phrase_groups[0];
    let conn = rusqlite::Connection::open(r.root().join("library.db")).unwrap();
    assert_eq!(
        conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row("SELECT value FROM meta WHERE key='seeded_udp'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        "1"
    );
    assert!(builtin.builtin && builtin.enabled);
    assert_eq!(builtin.priority, 10);
    assert_eq!(builtin.name, "自建短语");
    assert_eq!(builtin.source, SourceKind::Manual);
    r.fail(Command::UninstallPack(builtin.id), ErrorKind::Invalid);
    for name in ["  ".into(), "字".repeat(257)] {
        r.fail(
            Command::CreatePartition {
                kind: PartitionKind::Dict,
                name,
            },
            ErrorKind::Invalid,
        );
    }
    let a = create(&mut r, PartitionKind::Dict, "甲");
    let b = create(&mut r, PartitionKind::Dict, "乙");
    r.fail(
        Command::RenamePartition {
            id: a,
            name: "".into(),
        },
        ErrorKind::Invalid,
    );
    r.run(Command::RenamePartition {
        id: a,
        name: "词库".into(),
    });
    let v = r.run(Command::MovePartition { id: b, up: true }).view;
    assert_eq!((v.packs[0].id, v.packs[0].priority), (b, 10));
    assert_eq!((v.packs[1].id, v.packs[1].priority), (a, 20));
    assert_eq!(v.packs[1].name, "词库");
    assert_eq!(v.phrase_groups[0], *builtin);
    r.run(Command::MovePartition { id: b, up: false });
    r.run(Command::EnablePack {
        id: b,
        enabled: false,
    });
    r.run(Command::UninstallPack(a));
    r.restart();
    let v = r.run(Command::Load).view;
    assert!(v.dirty.is_empty());
    assert_eq!(v.packs.len(), 1);
    assert!(!v.packs[0].enabled);
    assert_eq!((v.packs[0].id, v.packs[0].priority), (b, 20));
}

#[test]
fn phrase_priority_conflicts_and_cascade_are_group_local() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let v = r.run(Command::QuickAdd(phrase("abc", "手动", 1))).view;
    let original = &v.phrases[0];
    let renamed = r
        .run(Command::RenamePartition {
            id: original.group_id,
            name: "个人".into(),
        })
        .view;
    assert!(renamed.dirty.is_empty());
    for value in [phrase("abc", "手动", 2), phrase("abc", "占位", 1)] {
        r.fail(
            Command::PutPhrase {
                id: None,
                group: None,
                value,
            },
            ErrorKind::Conflict,
        );
    }
    let p = r.preview(
        Target::NewPhraseGroup("外部".into()),
        Format::Auto,
        "abc,1=导入\nabc,2=手动",
    );
    let v = r.accept(p.token, false).view;
    let group = v.phrase_groups[1].id;
    assert_eq!(v.phrase_groups[1].source, SourceKind::Sogou);
    assert_eq!(v.phrases.len(), 3);
    assert!(v.phrases[0].conflict && v.phrases[1].conflict && !v.phrases[2].conflict);
    assert_eq!(filter_phrases(&v.phrases, "外部"), [1, 2]);
    r.run(Command::Apply);
    let t = udp::decode(&r.read(Slot::Udp)).unwrap();
    assert_eq!(t.rows.len(), 2);
    assert_eq!(t.rows[0].value, original.phrase);
    let v = r
        .run(Command::MovePartition {
            id: group,
            up: true,
        })
        .view;
    assert_eq!(v.phrases[0].group_id, group);
    assert_eq!(v.dirty, [Slot::Udp]);
    r.run(Command::Apply);
    let t = udp::decode(&r.read(Slot::Udp)).unwrap();
    assert_eq!(t.rows[0].value.text, "导入");
    assert_eq!(t.rows[1].value, phrase("abc", "手动", 2));
    let v = r
        .run(Command::EnablePack {
            id: group,
            enabled: false,
        })
        .view;
    assert!(v.phrases.iter().all(|r| !r.conflict));
    assert!(!v.phrases[0].enabled);
    let v = r.run(Command::UninstallPack(group)).view;
    assert_eq!(v.phrases.len(), 1);
    assert_eq!(v.phrases[0].id, original.id);
    assert_eq!(v.phrases[0].phrase, original.phrase);
    r.run(Command::Apply);
    assert_eq!(udp::decode(&r.read(Slot::Udp)).unwrap().rows.len(), 1);
    r.restart();
    let v = r.run(Command::Load).view;
    assert!(v.dirty.is_empty());
    assert_eq!(v.phrase_groups.len(), 1);
    assert_eq!(v.phrase_groups[0].name, "个人");
}

#[test]
fn discard_clears_history_draft_but_preserves_sqlite_edits() {
    let mut r = Rig::new(&[(Slot::History, history())]);
    r.run(Command::Load);
    let group = create(&mut r, PartitionKind::Phrase, "临时");
    let value = phrase("x", &"😀".repeat(250), 1);
    let v = r
        .run(Command::PutPhrase {
            id: None,
            group: Some(group),
            value: value.clone(),
        })
        .view;
    let id = v.phrases[0].id;
    r.fail(
        Command::PutPhrase {
            id: Some(id),
            group: None,
            value: phrase("x", &"文".repeat(501), 1),
        },
        ErrorKind::Invalid,
    );
    r.run(Command::PutPhrase {
        id: Some(id),
        group: None,
        value: value.clone(),
    });
    r.fail(
        Command::DeletePhrases(vec![id, RowId(999)]),
        ErrorKind::Changed,
    );
    r.run(Command::ClearHistory);
    let v = r.run(Command::Discard).view;
    assert_eq!(v.dirty, [Slot::Udp]);
    assert_eq!(v.history_bytes, Some(history().len() as u64));
    assert_eq!(v.phrases[0].id, id);
    assert_eq!(v.phrases[0].phrase, value);
    assert_eq!(v.phrases[0].group_id, v.phrase_groups[0].id);
}

#[test]
fn word_crud_auto_and_explicit_readings_are_partition_scoped() {
    let mut r = Rig::new(&[]);
    let builtin = r.run(Command::Load).view.phrase_groups[0].id;
    let pack = create(&mut r, PartitionKind::Dict, "A");
    let other = create(&mut r, PartitionKind::Dict, "B");
    let put = |pack, id, text: &str, code: Option<&str>, weight| Command::PutWord {
        pack,
        id,
        text: text.to_owned(),
        code: code.map(str::to_owned),
        weight,
    };
    r.fail(put(builtin, None, "银行", None, None), ErrorKind::Invalid);
    r.run(put(pack, None, "银行", Some(" "), None));
    r.run(put(pack, None, "音乐", Some("yin yue"), Some(u32::MAX)));
    r.fail(put(pack, None, "银行", None, None), ErrorKind::Conflict);
    let rows = words(&mut r, pack);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].word.weight, Some(u32::MAX));
    assert_eq!(rows[1].word.syllables, ["yin", "hang"]);
    assert_eq!(filter_word_rows(&rows, "yinhang"), [1]);
    let id = rows[0].id;
    r.fail(put(other, Some(id), "测试", None, None), ErrorKind::Changed);
    r.run(put(pack, Some(id), "重庆", Some("chong qing"), Some(9)));
    r.fail(
        Command::DeleteWords {
            pack: other,
            ids: vec![id],
        },
        ErrorKind::Changed,
    );
    r.fail(
        Command::DeleteWords {
            pack,
            ids: vec![id, RowId(999)],
        },
        ErrorKind::Changed,
    );
    r.restart();
    let v = r.run(Command::Load).view;
    assert_eq!(v.packs[0].words, 2);
    let rows = words(&mut r, pack);
    assert_eq!((rows[0].id, rows[0].word.text.as_str()), (id, "重庆"));
    r.run(Command::DeleteWords {
        pack,
        ids: vec![id],
    });
    assert_eq!(words(&mut r, pack).len(), 1);
    r.run(Command::Apply);
    assert!(r.live_words().contains_key("银行"));
    assert!(
        r.run(put(pack, Some(rows[1].id), "银行", None, Some(10)))
            .view
            .dirty
            .is_empty()
    );
}

#[test]
fn top_n_uses_priority_weight_then_id_and_never_evicts_learning() {
    let mut table = udl::decode(&one()).unwrap();
    let learned = table.rows[0].raw;
    let mut tombstone = table.rows[0].clone();
    tombstone.raw[11] = 0xaa;
    table.rows.resize(udl::MAX - 2, tombstone);
    let mut r = Rig::new(&[(Slot::Udl, table.encode(None).unwrap().to_vec())]);
    r.run(Command::Load);
    let a = r.pack(
        "A",
        "银行\tyin hang\t1\n音乐\tyin yue\t20\n用户\tyong hu\t20\n学习\txue xi",
    );
    let p = r.preview(
        Target::NewPack("B".into()),
        Format::Auto,
        "中国\tzhong guo\t999\n音乐\tyin yue\t100",
    );
    let reply = r.accept(p.token, false);
    let b = reply.view.packs[1].id;
    assert!(
        reply
            .warnings
            .iter()
            .any(|w| w.contains("前 2 词") && w.contains("其余 3 词"))
    );
    assert_eq!(reply.view.packs[0].contributed, 1);
    assert_eq!(reply.view.packs[1].contributed, 0);
    let applied = r.run(Command::Apply);
    assert!(applied.warnings.iter().any(|w| w.contains("20,000")));
    let live = udl::decode(&r.read(Slot::Udl)).unwrap();
    assert_eq!(live.rows.len(), udl::MAX);
    assert!(live.rows.iter().any(|r| r.raw == learned));
    let keys = r.live_words();
    assert!(keys.contains_key("音乐") && keys.contains_key("用户"));
    assert!(!keys.contains_key("中国"));
    r.run(Command::MovePartition { id: b, up: true });
    r.run(Command::Apply);
    let keys = r.live_words();
    assert!(keys.contains_key("中国") && keys.contains_key("音乐"));
    assert!(!keys.contains_key("用户"));
    assert_eq!(words(&mut r, a).len(), 4);
    r.restart();
    assert!(r.run(Command::Load).view.dirty.is_empty());
    r.run(Command::UninstallPack(b));
    r.run(Command::Apply);
    assert!(r.live_words().contains_key("用户"));
}

#[test]
fn portable_v2_restores_all_groups_sources_and_priorities() {
    let mut a = Rig::new(&[(Slot::Udp, udp_bytes())]);
    a.run(Command::Load);
    a.run(Command::PutPhrase {
        id: None,
        group: None,
        value: phrase("m", "多行\n\n文本", 1),
    });
    let p = a.preview(
        Target::NewPhraseGroup("导入".into()),
        Format::Auto,
        "abc,2=短语",
    );
    let g = a.accept(p.token, false).view.phrase_groups[2].id;
    a.run(Command::MovePartition { id: g, up: true });
    a.run(Command::EnablePack {
        id: g,
        enabled: false,
    });
    let rime = a.pack("拼音", "银行\tyin hang\t54");
    let empty = create(&mut a, PartitionKind::Dict, "空");
    a.run(Command::MovePartition {
        id: empty,
        up: true,
    });
    a.run(Command::EnablePack {
        id: rime,
        enabled: false,
    });
    let path = a.dir.join("backup.mspy.json");
    a.run(Command::ExportBundle { path: path.clone() });
    let bytes = fs::read(&path).unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["schema"], 2);
    let mut b = Rig::new(&[]);
    b.run(Command::Load);
    let v = b.run(Command::ImportBundle { path: path.clone() }).view;
    assert_eq!(v.phrase_groups.len(), 3);
    assert_eq!(v.phrases[0].phrase.text, "多行\n\n文本");
    assert_eq!(v.phrase_groups[1].source, SourceKind::Sogou);
    assert_eq!(v.phrase_groups[1].priority, 20);
    assert!(!v.phrase_groups[1].enabled);
    assert_eq!(v.phrase_groups[2].source, SourceKind::System);
    assert_eq!(v.packs[0].words, 0);
    assert_eq!(v.packs[1].source, SourceKind::Rime);
    assert_eq!(v.packs[1].priority, 20);
    assert!(!v.packs[1].enabled);
    assert_eq!(words(&mut b, v.packs[1].id)[0].word.weight, Some(54));
    b.restart();
    b.run(Command::Load);
    let again = b.run(Command::ImportBundle { path });
    assert!(matches!(
        again.detail,
        Detail::BundleImported {
            phrases: 0,
            packs: 0
        }
    ));
    let output = b.dir.join("again.mspy.json");
    b.run(Command::ExportBundle {
        path: output.clone(),
    });
    assert_eq!(fs::read(output).unwrap(), bytes);
}

#[test]
fn legacy_bundle_merges_builtin_and_invalid_entries_roll_back_everything() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.run(Command::QuickAdd(phrase("abc", "本机", 1)));
    let path = r.dir.join("v1.mspy.json");
    let mut doc = serde_json::json!({
        "kind":"mspy-bundle","phrases":[phrase("abc","冲突",1),phrase("old","旧版",1)],
        "packs":[{"name":"旧词库","enabled":false,"words":[{"text":"银行","syllables":["bad","hang"],"weight":null}]}],
        "settings":Settings::default()
    });
    store::save(&path, &doc).unwrap();
    r.fail(
        Command::ImportBundle { path: path.clone() },
        ErrorKind::Invalid,
    );
    let v = r.run(Command::Discard).view;
    assert_eq!(v.phrases.len(), 1);
    assert!(v.packs.is_empty());
    doc["packs"][0]["words"][0]["syllables"][0] = "yin".into();
    store::save(&path, &doc).unwrap();
    let reply = r.run(Command::ImportBundle { path: path.clone() });
    assert!(!reply.warnings.is_empty());
    assert_eq!(reply.view.phrase_groups.len(), 1);
    assert_eq!(reply.view.phrases[0].phrase.text, "本机");
    assert_eq!(reply.view.phrases[1].phrase.text, "旧版");
    assert!(!reply.view.packs[0].enabled);
    assert!(matches!(
        r.run(Command::ImportBundle { path }).detail,
        Detail::BundleImported {
            phrases: 0,
            packs: 0
        }
    ));
}

#[test]
fn local_dictionary_exceeds_native_limit_without_truncating_sqlite() {
    use std::fmt::Write;
    let mut r = Rig::new(&[(Slot::Udl, one())]);
    r.run(Command::Load);
    let mut input = String::new();
    for i in 0..=udl::MAX {
        let ch = char::from_u32(0x4e00 + i as u32).unwrap();
        writeln!(input, "一{ch}\tyi yi\t{i}").unwrap();
    }
    let p = r.preview(Target::NewPack("大词库".into()), Format::Rime, &input);
    let reply = r.accept(p.token, false);
    let pack = &reply.view.packs[0];
    assert_eq!(pack.words, 20_001);
    assert_eq!(pack.contributed, 19_999);
    assert!(
        reply
            .warnings
            .iter()
            .any(|s| s.contains("前 19999 词") && s.contains("其余 2 词"))
    );
    r.run(Command::Apply);
    let live = r.live_words();
    assert_eq!(live.len(), udl::MAX);
    assert!(!live.contains_key("一一"));
    assert!(live.contains_key("一丂"));
    assert_eq!(live["测试"], udl::decode(&one()).unwrap().rows[0].raw);
    r.restart();
    let v = r.run(Command::Load).view;
    assert!(v.dirty.is_empty());
    assert_eq!(v.packs[0].words, 20_001);
}

#[test]
fn interleaved_metadata_and_timestamp_changes_are_clean() {
    let mut native = udp::decode(&udp_bytes()).unwrap();
    let mut hidden = udp_bytes();
    hidden[77] = 1;
    native.rows.extend(udp::decode(&hidden).unwrap().rows);
    let mut r = Rig::new(&[
        (Slot::Udp, native.encode(None).unwrap().unwrap().to_vec()),
        (Slot::Udl, one()),
    ]);
    let v = r.run(Command::Load).view;
    assert!(v.dirty.is_empty());
    assert_eq!(v.phrases.len(), 1);
    r.replace(
        Slot::Udp,
        native.encode(Some(42)).unwrap().unwrap().to_vec(),
    );
    let mut udl = one();
    set(&mut udl, 20, 42);
    r.replace(Slot::Udl, udl);
    assert!(r.run(Command::Load).view.dirty.is_empty());
    assert!(matches!(r.run(Command::Apply).detail, Detail::None));
    assert_eq!(r.disk.0.lock().unwrap().commits, 0);
}
