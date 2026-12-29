use super::*;

#[test]
fn stable_search_over_one_hundred_thousand_rows() {
    let mut rows = vec![
        PhraseRow {
            id: RowId(1),
            group_id: PackId(1),
            group_source: SourceKind::Manual,
            group_name: "自建短语".into(),
            enabled: true,
            phrase: phrase("s", "短语", 1),
            conflict: false
        };
        100_002
    ];
    rows[7].phrase.text = "mixed汉字".into();
    rows[100_001].phrase.code = "mixed".into();
    assert_eq!(filter_phrases(&rows, "  MIXED "), [7, 100_001]);
    assert_eq!(filter_phrases(&rows, "汉字"), [7]);
    assert_eq!(filter_phrases(&rows, "").len(), rows.len());
    let words = [annotate::annotate("重庆", None, None).unwrap().0];
    for query in ["重庆", "CHONG QING", "ongqi", "chongqing"] {
        assert_eq!(filter_words(&words, query), [0]);
    }
}

#[test]
fn malformed_candidate_order_and_unknown_kind() {
    let mut pin = fixture(2048, &[PIN]);
    set(&mut pin, 20, 2);
    set(&mut pin, 1024, 2);
    set(&mut pin, 1126, 1);
    assert!(pinned::decode(Slot::Pinned, &pin).is_err());
    set(&mut pin, 1126, 3);
    pin[1024 + 13] = 65;
    assert!(pinned::decode(Slot::Pinned, &pin).is_err());
    pin[1024 + 13] = 0;
    pin[1024 + 12] = 45;
    assert!(!codec::capability(Slot::Pinned, Some(&pin)).writable);
    let mut del = fixture(2048, &[PIN, DEL]);
    set(&mut del, 20, 2);
    set(&mut del, 1024, 2);
    set(&mut del, 1032, 1);
    assert!(pinned::decode(Slot::Deleted, &del).is_err());
}

#[test]
fn stable_udp_tie_order() {
    let mut t = udp::Table::default();
    for (i, code) in ["z", "a", "z", "b"].iter().enumerate() {
        t.rows.push(
            udp::create(
                RowId(i as u64 + 1),
                phrase(code, &i.to_string(), 1),
                None,
                0,
            )
            .unwrap(),
        );
    }
    t.sort();
    let table = udp::decode(&t.encode(None).unwrap().unwrap()).unwrap();
    assert_eq!(
        table
            .rows
            .iter()
            .map(|r| r.value.text.as_str())
            .collect::<Vec<_>>(),
        ["1", "3", "0", "2"]
    );
    assert_eq!(table.rows.iter().filter(|r| r.value.code == "z").count(), 2);
}
#[test]
fn out_of_order_buckets_rejected_even_with_correct_histogram() {
    let mut t = udl::decode(&one()).unwrap();
    let w = annotate::annotate("银行", None, None).unwrap().0;
    t.rows
        .push(udl::Row::new(udl::Key::from_word(&w).unwrap(), 123).unwrap());
    let mut b = t.encode(None).unwrap().to_vec();
    b[0x2400..0x2400 + 120].rotate_left(60);
    assert!(udl::decode(&b).is_err());
}

#[test]
fn rime_stem_and_percentage_weight_accepted() {
    let dir = std::env::temp_dir().join(format!("mspy-rime-edge-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("rime_ice.dict.yaml");
    fs::write(
        &path,
        "---\nname: rime_ice\ncolumns:\n  - text\n  - code\n  - weight\n  - stem\n...\n测试\tce shi\t50%\tcs\n银行\tyin hang\t100\tyh\n",
    )
    .unwrap();
    let batch = import::parse(
        ImportRequest {
            path: path.clone(),
            format: Format::Auto,
            target: Target::NewPack("雾凇测试".into()),
        },
        1,
        PartitionKind::Dict,
    )
    .unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(batch.preview.accepted, 2);
    assert_eq!(batch.preview.rejected, 0);
    assert_eq!(batch.words[0].0.weight, None);
    assert_eq!(batch.words[1].0.weight, Some(100));
}

#[test]
fn scel_trailing_zero_padding_tolerated() {
    let dir = std::env::temp_dir().join(format!("mspy-scel-edge-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("padded.scel");
    let mut b = vec![0u8; 0x2628];
    b[0..8].copy_from_slice(b"\x40\x15\x00\x00DCS\x01");
    b[8..12].copy_from_slice(&1u32.to_le_bytes());
    b[0x1540..0x1544].copy_from_slice(&[0x9d, 0x01, 0x00, 0x00]);
    let mut py = 0x1544;
    for (idx, s) in [(0u16, "ce"), (1u16, "shi")] {
        let u16s: Vec<u16> = s.encode_utf16().collect();
        b[py..py + 2].copy_from_slice(&idx.to_le_bytes());
        b[py + 2..py + 4].copy_from_slice(&((u16s.len() * 2) as u16).to_le_bytes());
        py += 4;
        for u in u16s {
            b[py..py + 2].copy_from_slice(&u.to_le_bytes());
            py += 2;
        }
    }
    b.extend_from_slice(&1u16.to_le_bytes()); // count = 1
    b.extend_from_slice(&4u16.to_le_bytes()); // 2 syllable ids
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    let word: Vec<u16> = "测试".encode_utf16().collect();
    b.extend_from_slice(&((word.len() * 2) as u16).to_le_bytes());
    for u in word {
        b.extend_from_slice(&u.to_le_bytes());
    }
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&42u16.to_le_bytes());
    b.extend_from_slice(&[0u8; 16]); // trailing zero padding
    fs::write(&path, &b).unwrap();
    let batch = import::parse(
        ImportRequest {
            path,
            format: Format::Auto,
            target: Target::NewPack("搜狗填充测试".into()),
        },
        2,
        PartitionKind::Dict,
    )
    .unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(batch.preview.accepted, 1);
    assert_eq!(batch.words[0].0.text, "测试");
    assert_eq!(batch.words[0].0.weight, Some(42));
}

#[test]
fn bundle_round_trip_preserves_multiline_phrases_packs_and_settings() {
    struct MemIme(Image);
    impl LiveIme for MemIme {
        fn read(&mut self) -> Result<Image> {
            Ok(self.0.clone())
        }
        fn commit(&mut self, _: &Image, changes: &Image) -> Result<CommitReport> {
            for (s, b) in changes {
                self.0.insert(*s, b.clone());
            }
            Ok(CommitReport {
                reload: Reload::Pending,
                warning: None,
            })
        }
    }
    let empty_image = || -> Image { Slot::ALL.into_iter().map(|s| (s, None)).collect() };
    let dir = std::env::temp_dir().join(format!("mspy-bundle-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let root_a = dir.join("pc-a");
    let root_b = dir.join("pc-b");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    let pack_src = dir.join("pack.txt");
    fs::write(&pack_src, "测试\n银行\n").unwrap();
    let bundle_path = dir.join("backup.mspy.json");

    let mut a = Engine::new(root_a, Box::new(MemIme(empty_image())));
    let r = a.execute(0, Command::Load).unwrap();
    let r = a
        .execute(
            r.view.revision,
            Command::PutPhrase {
                group: None,
                id: None,
                value: phrase("para", "第一行\n\n第二行", 1),
            },
        )
        .unwrap();
    let prev = a
        .execute(
            r.view.revision,
            Command::PreviewImport(ImportRequest {
                path: pack_src,
                format: Format::Auto,
                target: Target::NewPack("常用词库".into()),
            }),
        )
        .unwrap();
    let Detail::Preview(p) = prev.detail else {
        panic!("expected preview");
    };
    let r = a
        .execute(
            prev.view.revision,
            Command::AcceptImport {
                token: p.token,
                policy: ConflictPolicy::KeepExisting,
                allow_ambiguous: false,
            },
        )
        .unwrap();
    let r = a
        .execute(
            r.view.revision,
            Command::SaveSettings(Settings {
                theme: Theme::Dark,
                backdrop: false,
                tray: true,
                quick_add_hotkey: true,
            }),
        )
        .unwrap();
    let exported = a
        .execute(
            r.view.revision,
            Command::ExportBundle {
                path: bundle_path.clone(),
            },
        )
        .unwrap();
    assert!(matches!(exported.detail, Detail::Exported(2)));

    let mut b = Engine::new(root_b, Box::new(MemIme(empty_image())));
    let r = b.execute(0, Command::Load).unwrap();
    let imported = b
        .execute(
            r.view.revision,
            Command::ImportBundle {
                path: bundle_path.clone(),
            },
        )
        .unwrap();
    assert!(matches!(
        imported.detail,
        Detail::BundleImported {
            phrases: 1,
            packs: 1
        }
    ));
    assert_eq!(imported.view.phrases.len(), 1);
    assert_eq!(imported.view.phrases[0].phrase.text, "第一行\n\n第二行");
    assert_eq!(imported.view.packs.len(), 1);
    assert_eq!(imported.view.packs[0].name, "常用词库");
    assert_eq!(imported.view.settings.theme, Theme::Dark);
    assert!(imported.view.settings.tray);

    // Re-importing the exact same bundle is idempotent
    let again = b
        .execute(
            imported.view.revision,
            Command::ImportBundle { path: bundle_path },
        )
        .unwrap();
    assert!(matches!(
        again.detail,
        Detail::BundleImported {
            phrases: 0,
            packs: 0
        }
    ));
    drop((a, b));
    let _ = fs::remove_dir_all(&dir);
}
