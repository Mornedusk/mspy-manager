use super::*;
use std::path::Path;

#[test]
fn missing_staged_payload_aborts_before_commit() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let id = r.pack("A", "测试\tce shi");
    fs::remove_file(r.root().join(format!("packs/{}/1.jsonl", id.0))).unwrap();
    r.fail(Command::Apply, ErrorKind::Io);
    assert_eq!(r.disk.0.lock().unwrap().commits, 0);
    assert!(!r.root().join("pending.json").exists());
}

#[test]
fn corrupt_payload_blocks_uninstall_and_preserves_live_bytes() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let id = r.pack("A", "测试\tce shi");
    r.run(Command::Apply);
    let live = r.read(Slot::Udl);
    fs::write(r.root().join(format!("packs/{}/1.jsonl", id.0)), b"damaged").unwrap();
    r.fail(Command::UninstallPack(id), ErrorKind::BadFormat);
    assert_eq!(r.read(Slot::Udl), live);
}

#[test]
fn native_import_keeps_header_and_hidden_rows() {
    let mut input = udp_bytes();
    input[12] = 42;
    input[40] = 0xfe;
    input[77] = 1;
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let p = r.preview(Target::Phrases, Format::MsDat, &input);
    assert_eq!(p.accepted, 1);
    assert!(r.accept(p.token, false).view.phrases.is_empty());
    r.run(Command::Apply);
    let out = r.read(Slot::Udp);
    input[32..40].copy_from_slice(&out[32..40]);
    assert_eq!(input, out);
}
#[test]
fn no_op_import_and_delete_last_phrase() {
    let mut r = Rig::new(&[(Slot::Udp, udp_bytes())]);
    let v = r.run(Command::Load).view;
    let p = r.preview(Target::Phrases, Format::MsDat, udp_bytes());
    assert_eq!(p.duplicates, 1);
    let after = r.accept(p.token, false).view;
    assert!(after.dirty.is_empty());
    assert!(Arc::ptr_eq(&v.phrases, &after.phrases));
    assert!(matches!(r.run(Command::Apply).detail, Detail::None));
    assert_eq!(r.disk.0.lock().unwrap().commits, 0);
    r.run(Command::DeletePhrases(vec![v.phrases[0].id]));
    r.run(Command::Apply);
    assert!(r.disk.read().unwrap()[&Slot::Udp].is_none());
}
#[test]
fn weight_order_and_reviewed_replacement() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let p = r.preview(Target::Phrases, Format::Rime, "甲\ta\t1\n乙\ta\t300");
    let v = r.accept(p.token, false).view;
    assert_eq!(v.phrases[0].phrase, phrase("a", "乙", 1));
    assert_eq!(v.phrases[1].phrase, phrase("a", "甲", 2));
    let p = r.preview(Target::Phrases, Format::Text, "a=丙");
    assert_eq!(p.conflicts, 1);
    let v2 = r
        .run(Command::AcceptImport {
            token: p.token,
            allow_ambiguous: false,
            policy: ConflictPolicy::Replace,
        })
        .view;
    assert_eq!(v2.phrases[0].id, v.phrases[0].id);
    assert_eq!(v2.phrases[0].phrase.text, "丙");
}

#[test]
fn external_file_and_entry_limits() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let path = r.dir.join("too-large");
    fs::File::create(&path)
        .unwrap()
        .set_len(128 * 1024 * 1024 + 1)
        .unwrap();
    r.fail(
        Command::PreviewImport(ImportRequest {
            path,
            format: Format::Auto,
            target: Target::Phrases,
        }),
        ErrorKind::Invalid,
    );
    bad_import(
        &mut r,
        Target::Phrases,
        Format::Text,
        "x\n".repeat(1_000_001).as_bytes(),
        ErrorKind::Invalid,
    );
}

#[derive(Default)]
struct Disk {
    image: Image,
    commits: usize,
    failure: Option<usize>,
}
#[derive(Clone)]
struct Fake(Arc<Mutex<Disk>>);
impl LiveIme for Fake {
    fn read(&mut self) -> Result<Image> {
        Ok(self.0.lock().unwrap().image.clone())
    }
    fn commit(&mut self, expected: &Image, changes: &Image) -> Result<CommitReport> {
        let mut disk = self.0.lock().unwrap();
        if expected != &disk.image {
            return Err(changed());
        }
        disk.commits += 1;
        let count = disk.failure.take();
        for (&s, b) in changes.iter().take(count.unwrap_or(usize::MAX)) {
            disk.image.insert(s, b.clone());
        }
        if count.is_some() {
            return Err(Error::new(ErrorKind::Io, "simulated failure"));
        }
        Ok(CommitReport {
            reload: Reload::Pending,
            warning: None,
        })
    }
}
struct Rig {
    dir: PathBuf,
    engine: Engine,
    disk: Fake,
    rev: u64,
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
impl Rig {
    fn new(slots: &[(Slot, Vec<u8>)]) -> Self {
        static ID: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::temp_dir().join(format!(
            "mspy-core-{}-{}-{}",
            std::process::id(),
            store::millis().unwrap(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let mut image: BTreeMap<_, _> = Slot::ALL.into_iter().map(|s| (s, None)).collect();
        for (s, b) in slots {
            image.insert(*s, Some(b.clone().into()));
        }
        let disk = Fake(Arc::new(Mutex::new(Disk {
            image,
            ..Disk::default()
        })));
        let engine = Engine::new(dir.join("data"), Box::new(disk.clone()));
        Self {
            dir,
            engine,
            disk,
            rev: 0,
        }
    }
    fn root(&self) -> PathBuf {
        self.dir.join("data")
    }
    fn run(&mut self, cmd: Command) -> Reply {
        let reply = self.engine.execute(self.rev, cmd).unwrap();
        self.rev = reply.view.revision;
        reply
    }
    fn fail(&mut self, cmd: Command, kind: ErrorKind) {
        assert_eq!(self.engine.execute(self.rev, cmd).unwrap_err().kind, kind);
    }
    fn read(&mut self, s: Slot) -> Vec<u8> {
        self.disk.read().unwrap()[&s].clone().unwrap().to_vec()
    }
    fn replace(&self, s: Slot, b: Vec<u8>) {
        self.disk.0.lock().unwrap().image.insert(s, Some(b.into()));
    }
    fn preview(&mut self, target: Target, format: Format, data: impl AsRef<[u8]>) -> Preview {
        let path = self.dir.join("in");
        fs::write(&path, data).unwrap();
        let result = self.run(Command::PreviewImport(ImportRequest {
            target,
            format,
            path,
        }));
        let Detail::Preview(p) = result.detail else {
            panic!()
        };
        p
    }
    fn accept(&mut self, token: u64, allow_ambiguous: bool) -> Reply {
        self.run(Command::AcceptImport {
            token,
            allow_ambiguous,
            policy: ConflictPolicy::KeepExisting,
        })
    }
    fn pack(&mut self, name: &str, words: &str) -> PackId {
        let p = self.preview(Target::NewPack(name.into()), Format::Rime, words);
        let v = self.accept(p.token, false).view;
        v.packs.iter().find(|p| p.name == name).unwrap().id
    }
    fn live_words(&mut self) -> BTreeMap<String, [u8; 60]> {
        udl::decode(&self.read(Slot::Udl))
            .unwrap()
            .rows
            .into_iter()
            .map(|r| (r.key.text, r.raw))
            .collect()
    }
    fn restart(&mut self) {
        self.engine = Engine::new(self.root(), Box::new(self.disk.clone()));
        self.rev = 0;
    }
}

#[test]
fn profile_lease_blocks_competing_writers_and_releases_on_drop() {
    let mut r = Rig::new(&[]);
    let lease = store::ProfileLock::acquire(&r.root()).unwrap();
    assert_eq!(
        store::ProfileLock::acquire(&r.root()).unwrap_err().kind,
        ErrorKind::Busy
    );
    r.fail(Command::Load, ErrorKind::Busy);
    drop(lease);
    r.run(Command::Load);
    let preview = r.preview(Target::NewPack("A".into()), Format::Rime, "测试\tce shi");
    let lease = store::ProfileLock::acquire(&r.root()).unwrap();
    r.fail(Command::TakeSnapshot("busy".into()), ErrorKind::Busy);
    r.fail(Command::SaveSettings(Settings::default()), ErrorKind::Busy);
    r.fail(
        Command::AcceptImport {
            token: preview.token,
            policy: ConflictPolicy::KeepExisting,
            allow_ambiguous: false,
        },
        ErrorKind::Busy,
    );
    drop(lease);
    r.accept(preview.token, false);
    let lease = store::ProfileLock::acquire(&r.root()).unwrap();
    r.fail(Command::Apply, ErrorKind::Busy);
    assert_eq!(r.disk.0.lock().unwrap().commits, 0);
    drop(lease);
    r.run(Command::Apply);
}

#[test]
fn pack_update_skips_an_existing_immutable_revision() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let id = r.pack("A", "测试\tce shi");
    r.run(Command::Apply);
    let path = r.root().join(format!("packs/{}/2.jsonl", id.0));
    fs::write(&path, b"reserved").unwrap();
    let p = r.preview(Target::UpdatePack(id), Format::Rime, "银行\tyin hang");
    assert_eq!(r.accept(p.token, false).view.packs[0].revision, 3);
    r.run(Command::Apply);
    assert_eq!(fs::read(path).unwrap(), b"reserved");
    assert!(r.live_words().contains_key("银行"));
}

#[test]
fn unrelated_history_update_survives_udp_apply_and_refreshes_base() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let value = phrase("ms", "短语", 2);
    r.run(Command::PutPhrase {
        id: None,
        value: value.clone(),
    });
    r.replace(Slot::History, history());
    r.fail(Command::TakeSnapshot("stale".into()), ErrorKind::Changed);
    let reply = r.run(Command::Apply);
    assert_eq!(reply.view.history_bytes, Some(history().len() as u64));
    assert!(reply.view.dirty.is_empty());
    assert_eq!(reply.view.snapshots[0].slots, [Slot::Udp]);
    assert_eq!(r.read(Slot::History), history());
    assert_eq!(
        udp::decode(&r.read(Slot::Udp)).unwrap().rows[0].value,
        value
    );
    r.run(Command::TakeSnapshot("fresh".into()));
    assert_eq!(r.run(Command::ClearHistory).view.dirty, [Slot::History]);
}

#[test]
fn independent_udp_edits_refresh_rows_after_pack_apply() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.pack("A", "测试\tce shi");
    r.replace(Slot::Udp, udp_bytes());
    let reply = r.run(Command::Apply);
    assert_eq!(reply.view.phrases[0].phrase.code, "ztestms");
    r.run(Command::QuickAdd(phrase("a", "一", 1)));
    assert_eq!(udp::decode(&r.read(Slot::Udp)).unwrap().rows.len(), 2);
}

#[test]
fn clock_rollback_keeps_the_just_created_backup_restorable() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.run(Command::SaveSettings(Settings {
        keep_snapshots: 1,
        ..Settings::default()
    }));
    let first = r.run(Command::QuickAdd(phrase("a", "一", 1)));
    let old = first.view.snapshots[0].id;
    let path = r.root().join(format!("snapshots/{}/manifest.json", old.0));
    let mut record: serde_json::Value = store::read(&path).unwrap();
    record["info"]["unix_ms"] = u64::MAX.into();
    store::save(&path, &record).unwrap();
    let before = r.read(Slot::Udp);
    let second = r.run(Command::QuickAdd(phrase("b", "二", 1)));
    let Detail::Applied { backup, .. } = second.detail else {
        panic!()
    };
    assert_eq!(second.view.snapshots.len(), 1);
    assert_eq!(second.view.snapshots[0].id, backup);
    assert_ne!(backup, old);
    r.run(Command::Restore(backup));
    assert_eq!(r.read(Slot::Udp), before);
}

#[test]
fn corrupt_history_is_skipped_but_corrupt_pending_recovery_blocks_load() {
    let mut r = Rig::new(&[(Slot::Udp, udp_bytes())]);
    r.run(Command::Load);
    let Detail::Saved(id) = r.run(Command::TakeSnapshot("old".into())).detail else {
        panic!()
    };
    let path = r.root().join(format!("snapshots/{}/manifest.json", id.0));
    fs::write(&path, b"invalid").unwrap();
    r.restart();
    let loaded = r.run(Command::Load);
    assert_eq!(loaded.view.phrases.len(), 1);
    assert!(loaded.view.snapshots.is_empty());
    assert!(
        loaded
            .warnings
            .iter()
            .any(|s| s.contains(&id.0.to_string()))
    );
    assert!(path.exists());
    let pending = r.root().join("pending.json");
    fs::write(&pending, b"invalid").unwrap();
    r.fail(Command::Load, ErrorKind::RecoveryRequired);
    assert!(pending.exists());
}

#[test]
fn pending_backup_is_protected_and_its_manifest_is_required() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let previous = r
        .run(Command::QuickAdd(phrase("a", "一", 1)))
        .view
        .snapshots[0]
        .id;
    r.disk.0.lock().unwrap().failure = Some(1);
    r.fail(
        Command::QuickAdd(phrase("b", "二", 1)),
        ErrorKind::RecoveryRequired,
    );
    let journal: serde_json::Value = store::read(&r.root().join("pending.json")).unwrap();
    let backup = SnapshotId(journal["backup"].as_u64().unwrap());
    let lease = store::ProfileLock::acquire(&r.root()).unwrap();
    let kept = snapshot::list(&r.root(), Some(1), Some(previous), &mut vec![]).unwrap();
    assert_eq!(kept.len(), 2);
    assert!(kept.iter().any(|s| s.id == backup));
    drop(lease);
    let path = r
        .root()
        .join(format!("snapshots/{}/manifest.json", backup.0));
    fs::write(path, b"invalid").unwrap();
    r.restart();
    r.fail(Command::Load, ErrorKind::RecoveryRequired);
    assert!(r.root().join("pending.json").exists());
}

#[test]
fn auto_rime_round_trip_preserves_equals_in_first_phrase() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let value = phrase("ms", "a=b", 3);
    r.run(Command::PutPhrase {
        id: None,
        value: value.clone(),
    });
    let path = r.dir.join("phrases.txt");
    r.run(Command::ExportPhrases {
        path: path.clone(),
        format: Format::Rime,
        selection: None,
    });
    r.run(Command::Discard);
    let Detail::Preview(p) = r
        .run(Command::PreviewImport(ImportRequest {
            path,
            target: Target::Phrases,
            format: Format::Auto,
        }))
        .detail
    else {
        panic!()
    };
    assert_eq!((p.accepted, p.rejected), (1, 0));
    assert_eq!(r.accept(p.token, false).view.phrases[0].phrase, value);
}

#[test]
fn overlapping_packs_count_only_unique_managed_keys_in_either_order() {
    let a = ("A", "测试\tce shi\n重复\tchong fu\n音乐\tyin yue");
    let b = ("B", "重复\tchong fu\n银行\tyin hang\n重要\tzhong yao");
    for order in [[a, b], [b, a]] {
        let mut r = Rig::new(&[(Slot::Udl, one())]);
        r.run(Command::Load);
        for (name, words) in order {
            r.pack(name, words);
        }
        let view = r.run(Command::Apply).view;
        let counts: BTreeMap<_, _> = view
            .packs
            .iter()
            .map(|p| (p.name.as_str(), p.contributed))
            .collect();
        assert_eq!(counts, BTreeMap::from([("A", 1), ("B", 2)]));
        let id = view.packs.iter().find(|p| p.name == "B").unwrap().id;
        let disabled = r.run(Command::EnablePack { id, enabled: false }).view;
        for p in &*disabled.packs {
            assert_eq!(p.contributed, if p.id == id { 0 } else { 2 });
        }
    }
}

#[test]
fn pack_ownership_learning_overlap_and_uninstall() {
    let mut rig = Rig::new(&[(Slot::Udl, one())]);
    rig.run(Command::Load);
    let a = rig.pack(
        "A",
        "测试\tce shi\n银行\tyin hang\n重要\tzhong yao\n重复\tchong fu\n",
    );
    let b = rig.pack("B", "重复\tchong fu\n音乐\tyin yue\n");
    rig.run(Command::Apply);
    let mut table = udl::decode(&rig.read(Slot::Udl)).unwrap();
    let learned = table
        .rows
        .iter_mut()
        .find(|r| r.key.text == "银行")
        .unwrap();
    learned.raw[8] = 3;
    learned.raw[9] = 4;
    learned.raw[59] = 39;
    rig.replace(Slot::Udl, table.encode(None).unwrap().to_vec());
    let mut expected = rig.live_words();
    assert_eq!(expected.len(), 5);
    expected.remove("重要");
    rig.restart();
    assert!(!rig.run(Command::Load).warnings.is_empty());
    rig.run(Command::EnablePack {
        id: a,
        enabled: false,
    });
    rig.run(Command::Apply);
    assert_eq!(rig.live_words(), expected);
    rig.run(Command::UninstallPack(a));
    let view = rig.run(Command::Apply).view;
    assert_eq!(view.packs.len(), 1);
    assert_eq!(view.packs[0].id, b);
    assert_eq!(rig.live_words(), expected);
    assert_eq!(rig.disk.0.lock().unwrap().commits, 2);
    rig.run(Command::UninstallPack(b));
    rig.run(Command::Apply);
    expected.remove("重复");
    expected.remove("音乐");
    assert_eq!(rig.live_words(), expected);
}
#[test]
fn externally_deleted_word_is_suppressed_across_update() {
    let mut rig = Rig::new(&[]);
    rig.run(Command::Load);
    let id = rig.pack("A", "银行\tyin hang\n测试\tce shi");
    rig.run(Command::Apply);
    let mut t = udl::decode(&rig.read(Slot::Udl)).unwrap();
    t.rows.retain(|r| r.key.text != "银行");
    rig.replace(Slot::Udl, t.encode(None).unwrap().to_vec());
    assert_eq!(rig.run(Command::Load).view.packs[0].contributed, 1);
    let p = rig.preview(
        Target::UpdatePack(id),
        Format::Rime,
        "银行\tyin hang\n音乐\tyin yue",
    );
    let v = rig.accept(p.token, false).view;
    assert_eq!(v.packs[0].revision, 2);
    rig.run(Command::Apply);
    assert_eq!(rig.live_words().keys().collect::<Vec<_>>(), ["音乐"]);
    let Detail::Words { rows, .. } = rig.run(Command::BrowsePack(id)).detail else {
        panic!()
    };
    assert_eq!(rows.len(), 2);
}
#[test]
fn tombstones_count_toward_capacity() {
    let mut t = udl::decode(&one()).unwrap();
    t.rows[0].raw[11] = 0xaa;
    t.rows.resize(20000, t.rows[0].clone());
    let bytes = t.encode(None).unwrap();
    let mut rig = Rig::new(&[(Slot::Udl, bytes.to_vec())]);
    rig.run(Command::Load);
    let p = rig.preview(Target::NewPack("A".into()), Format::Text, "银行");
    rig.fail(
        Command::AcceptImport {
            token: p.token,
            allow_ambiguous: false,
            policy: ConflictPolicy::KeepExisting,
        },
        ErrorKind::Invalid,
    );
    assert_eq!(rig.read(Slot::Udl), bytes.as_ref());
}
#[test]
fn quick_add_snapshot_and_absence_restore() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let Detail::Saved(id) = r.run(Command::TakeSnapshot("manual".into())).detail else {
        panic!()
    };
    let reply = r.run(Command::QuickAdd(phrase(" ZTest ", "短语", 1)));
    assert!(reply.view.dirty.is_empty());
    assert_eq!(reply.view.phrases[0].phrase.code, "ztest");
    assert_eq!(reply.view.snapshots.len(), 2);
    let Detail::Applied { backup, .. } = r.run(Command::Restore(id)).detail else {
        panic!()
    };
    assert!(r.disk.read().unwrap()[&Slot::Udp].is_none());
    assert_eq!(r.run(Command::Restore(backup)).view.phrases.len(), 1);
}
#[test]
fn settings_and_retention_preserve_manual() {
    let mut r = Rig::new(&[]);
    let first = r.run(Command::Load).view;
    let settings = Settings {
        keep_snapshots: 1,
        theme: Theme::Dark,
        ..Settings::default()
    };
    let view = r.run(Command::SaveSettings(settings.clone())).view;
    assert!(Arc::ptr_eq(&view.phrases, &first.phrases));
    r.run(Command::TakeSnapshot("manual".into()));
    r.run(Command::QuickAdd(phrase("a", "一", 1)));
    r.run(Command::QuickAdd(phrase("b", "二", 1)));
    r.restart();
    let view = r.run(Command::Load).view;
    assert_eq!(view.snapshots.len(), 2);
    assert!(view.snapshots.iter().any(|s| s.label == "manual"));
    assert_eq!(view.settings, settings);
}
#[test]
fn clearing_history_stages_and_is_recoverable() {
    let mut r = Rig::new(&[(Slot::History, history())]);
    assert_eq!(r.run(Command::Load).view.history_bytes, Some(5180));
    assert_eq!(r.run(Command::ClearHistory).view.dirty, [Slot::History]);
    assert_eq!(r.read(Slot::History), history());
    let Detail::Applied { backup, .. } = r.run(Command::Apply).detail else {
        panic!()
    };
    assert_eq!(r.read(Slot::History).len(), 5120);
    r.run(Command::Restore(backup));
    assert_eq!(r.read(Slot::History), history());
}
#[test]
fn mixed_failure_requires_explicit_recovery() {
    let mut r = Rig::new(&[(Slot::History, history())]);
    r.run(Command::Load);
    r.run(Command::ClearHistory);
    r.run(Command::PutPhrase {
        id: None,
        value: phrase("a", "一", 1),
    });
    r.disk.0.lock().unwrap().failure = Some(1);
    r.fail(Command::Apply, ErrorKind::RecoveryRequired);
    r.restart();
    r.fail(Command::Load, ErrorKind::RecoveryRequired);
    assert!(r.root().join("pending.json").exists());
    r.disk.0.lock().unwrap().image.insert(Slot::Udp, None);
    r.run(Command::Load);
    assert!(!r.root().join("pending.json").exists());
}
#[test]
fn completed_write_recovers_manifest() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let id = r.pack("pack", "测试\tce shi");
    r.disk.0.lock().unwrap().failure = Some(1);
    r.fail(Command::Apply, ErrorKind::RecoveryRequired);
    assert!(r.root().join("pending.json").exists());
    r.restart();
    let view = r.run(Command::Load).view;
    assert_eq!(view.packs[0].id, id);
    assert!(!r.root().join("pending.json").exists());
    r.run(Command::UninstallPack(id));
    r.run(Command::Apply);
    assert!(r.live_words().is_empty());
}
#[test]
fn changed_live_preimage_no_overwrite_and_quick_add_atomic_failure() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.disk.0.lock().unwrap().failure = Some(0);
    r.fail(Command::QuickAdd(phrase("a", "一", 1)), ErrorKind::Io);
    assert!(r.run(Command::Load).view.phrases.is_empty());
    r.run(Command::PutPhrase {
        id: None,
        value: phrase("a", "一", 1),
    });
    r.fail(Command::Load, ErrorKind::Busy);
    r.fail(Command::QuickAdd(phrase("b", "二", 1)), ErrorKind::Busy);
    r.replace(Slot::Udp, udp_bytes());
    r.fail(Command::Apply, ErrorKind::Changed);
    assert_eq!(r.read(Slot::Udp), udp_bytes());
    assert_eq!(r.run(Command::Discard).view.phrases.len(), 1);
}
#[test]
fn invalid_storage_and_corrupt_snapshot_fail_closed() {
    let mut r = Rig::new(&[(Slot::Udp, udp_bytes())]);
    r.run(Command::Load);
    let Detail::Saved(id) = r.run(Command::TakeSnapshot("manual".into())).detail else {
        panic!()
    };
    let path = r.root().join(format!("snapshots/{}/udp.bin", id.0));
    fs::write(path, [0; 118]).unwrap();
    r.fail(Command::Restore(id), ErrorKind::BadFormat);
    fs::write(
        r.root().join("manifest.json"),
        br#"{"schema":2,"data":{"generation":0,"packs":{},"hashes":{},"ownership":[]}}"#,
    )
    .unwrap();
    r.fail(Command::Load, ErrorKind::Unsupported);
}
#[test]
fn candidate_removals_and_unsupported_ids() {
    let mut pin = fixture(2048, &[PIN]);
    set(&mut pin, 20, 2);
    for i in 0..2 {
        let pos = 1024 + i * 102;
        set(&mut pin, pos, i as u32 + 1);
        pin[pos + 12] = 8;
        pin[pos + 13] = 5;
        pin[pos + 14..pos + 19].copy_from_slice(b"ceshi");
        pin[pos + 78..pos + 82].copy_from_slice(&[0x4b, 0x6d, 0xd5, 0x8b]);
    }
    let mut del = fixture(2048, &[PIN, DEL]);
    set(&mut del, 20, 1);
    set(&mut del, 1024, 1234);
    let mut r = Rig::new(&[(Slot::Pinned, pin), (Slot::Deleted, del)]);
    let v = r.run(Command::Load).view;
    assert_eq!(v.candidates.len(), 3);
    assert_eq!(v.candidates[0].text, "测试");
    assert_ne!(v.candidates[0].id, v.candidates[2].id);
    r.fail(
        Command::Pin(v.candidates[0].clone()),
        ErrorKind::Unsupported,
    );
    r.fail(
        Command::Block(v.candidates[0].clone()),
        ErrorKind::Unsupported,
    );
    r.run(Command::RemoveCandidates(vec![
        v.candidates[0].id,
        v.candidates[2].id,
    ]));
    r.run(Command::RemoveCandidates(vec![v.candidates[1].id]));
    r.run(Command::Apply);
    assert_eq!(r.read(Slot::Pinned).len(), 1024);
    assert_eq!(r.read(Slot::Deleted).len(), 1024);
}
#[test]
fn bad_live_slot_gated_independently() {
    let mut r = Rig::new(&[(Slot::History, vec![9, 9, 9]), (Slot::Pinned, vec![1])]);
    let v = r.run(Command::Load).view;
    assert!(!v.capabilities[&Slot::History].writable);
    r.fail(Command::ClearHistory, ErrorKind::Unsupported);
    r.run(Command::QuickAdd(phrase("ceshi", "测试", 1)));
    assert_eq!(r.read(Slot::History), [9, 9, 9]);
}
#[test]
fn ranked_text_and_boms() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let s = "abc,2= 空 格= \nabc,2=冲突\nabc,2=冲突\nv=拒绝\n";
    let mut le = vec![255, 254];
    le.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    let mut be = vec![254, 255];
    be.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
    for b in [
        s.as_bytes().to_vec(),
        format!("\u{feff}{s}").into_bytes(),
        le,
        be,
    ] {
        let p = r.preview(Target::Phrases, Format::SogouText, b);
        assert_eq!(
            (p.accepted, p.conflicts, p.duplicates, p.rejected),
            (2, 1, 1, 1)
        );
        r.run(Command::CancelImport(p.token));
    }
    let p = r.preview(Target::Phrases, Format::Text, s);
    r.fail(
        Command::AcceptImport {
            token: p.token,
            policy: ConflictPolicy::Reject,
            allow_ambiguous: false,
        },
        ErrorKind::Conflict,
    );
    let v = r.accept(p.token, false).view;
    assert_eq!(v.phrases[0].phrase, phrase("abc", " 空 格= ", 2));
}
#[test]
fn rime_column_order_import_tables_and_preview_tokens() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let data =
        "---\ncolumns: [code, weight, text]\nimport_tables:\n  - base\n...\nyin hang\t100\t银行\n";
    let p = r.preview(Target::NewPack("R".into()), Format::Rime, data);
    assert_eq!(p.accepted, 1);
    assert!(p.warnings.iter().any(|s| s.contains("import_tables")));
    let v = r.accept(p.token, false).view;
    let Detail::Words { rows, .. } = r.run(Command::BrowsePack(v.packs[0].id)).detail else {
        panic!()
    };
    assert_eq!(rows[0].weight, Some(100));
    let p = r.preview(Target::Phrases, Format::Auto, "短语\tduanyu\t3");
    let stale = r.rev;
    r.run(Command::PutPhrase {
        id: None,
        value: phrase("a", "一", 1),
    });
    assert_eq!(
        r.engine.execute(stale, Command::Apply).unwrap_err().kind,
        ErrorKind::Changed
    );
    r.fail(
        Command::AcceptImport {
            token: p.token,
            policy: ConflictPolicy::KeepExisting,
            allow_ambiguous: false,
        },
        ErrorKind::Changed,
    );
}
#[test]
fn ambiguity_requires_opt_in() {
    for allow in [false, true] {
        let mut r = Rig::new(&[]);
        r.run(Command::Load);
        let p = r.preview(Target::NewPack("A".into()), Format::Text, "行重\n重庆");
        assert_eq!(p.ambiguous, 1);
        assert_eq!(
            r.accept(p.token, allow).view.packs[0].words,
            1 + usize::from(allow)
        );
    }
}
fn scel() -> Vec<u8> {
    fn string(b: &mut Vec<u8>, s: &str) {
        b.extend(((s.encode_utf16().count() * 2) as u16).to_le_bytes());
        b.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    }
    let mut b = vec![0; 0x1540];
    b[..8].copy_from_slice(&[0x40, 0x15, 0, 0, 0x44, 0x43, 0x53, 1]);
    b.extend([0x9d, 1, 0, 0, 0, 0]);
    string(&mut b, "ce");
    b.extend([1, 0]);
    string(&mut b, "shi");
    b.resize(0x2628, 0);
    b.extend([2, 0, 4, 0, 0, 0, 1, 0]);
    for w in ["测试", "测式"] {
        string(&mut b, w);
        b.extend([4, 0, 35, 0, 0, 0]);
    }
    b
}
#[test]
fn scel_grouped_and_truncated() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let mut b = scel();
    let p = r.preview(Target::NewPack("scel".into()), Format::Auto, &b);
    assert_eq!(p.accepted, 2);
    let v = r.accept(p.token, false).view;
    let Detail::Words { rows, .. } = r.run(Command::BrowsePack(v.packs[0].id)).detail else {
        panic!()
    };
    assert_eq!(rows[1].syllables, ["ce", "shi"]);
    assert_eq!(rows[1].weight, Some(35));
    b.pop();
    bad_import(
        &mut r,
        Target::NewPack("bad".into()),
        Format::Scel,
        &b,
        ErrorKind::BadFormat,
    );
    let mut b = scel();
    b[0x262c] = 99;
    bad_import(
        &mut r,
        Target::NewPack("bad".into()),
        Format::Scel,
        &b,
        ErrorKind::BadFormat,
    );
}
fn bad_import(r: &mut Rig, target: Target, format: Format, data: &[u8], kind: ErrorKind) {
    let path = r.dir.join("bad");
    fs::write(&path, data).unwrap();
    r.fail(
        Command::PreviewImport(ImportRequest {
            path,
            format,
            target,
        }),
        kind,
    );
}
#[test]
fn native_magic_target_and_limits() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    assert_eq!(
        r.preview(Target::Phrases, Format::Auto, udp_bytes())
            .accepted,
        1
    );
    assert_eq!(
        r.preview(Target::NewPack("A".into()), Format::Auto, one())
            .accepted,
        1
    );
    bad_import(
        &mut r,
        Target::Phrases,
        Format::MsDat,
        &one(),
        ErrorKind::Invalid,
    );
    bad_import(
        &mut r,
        Target::Phrases,
        Format::Text,
        &[0xff, 0xfe, 0x00, 0xd8],
        ErrorKind::BadFormat,
    );
    bad_import(
        &mut r,
        Target::Phrases,
        Format::Text,
        &vec![b'a'; 1024 * 1024 + 1],
        ErrorKind::Invalid,
    );
}
#[test]
fn export_formats_and_destination_restrictions() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.run(Command::PutPhrase {
        id: None,
        value: phrase("ceshi", "测试", 3),
    });
    for (format, expected) in [
        (Format::Text, "ceshi=测试\n"),
        (Format::SogouText, "ceshi,3=测试\n"),
        (Format::Rime, "测试\tceshi\t3\n"),
        (Format::MsDat, ""),
    ] {
        let path = r.dir.join("out");
        r.run(Command::ExportPhrases {
            format,
            path: path.clone(),
            selection: None,
        });
        if format == Format::MsDat {
            assert_eq!(
                udp::decode(&fs::read(path).unwrap()).unwrap().rows[0]
                    .value
                    .rank,
                3
            )
        } else {
            assert_eq!(fs::read_to_string(path).unwrap(), expected)
        }
    }
    for path in [
        r.root().join("settings.json"),
        r.dir.join(Path::new("ChsPinyinUDL.dat")),
    ] {
        r.fail(
            Command::ExportPhrases {
                format: Format::Text,
                path,
                selection: None,
            },
            ErrorKind::Denied,
        );
    }
}
