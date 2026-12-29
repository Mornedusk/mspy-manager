use super::*;
use std::path::Path;

mod sqlite;

#[test]
fn another_session_invalidates_cached_compilation() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let id = r.pack("A", "测试\tce shi");
    let mut other = Engine::new(r.root(), Box::new(r.disk.clone()));
    let view = other.execute(0, Command::Load).unwrap().view;
    assert_eq!(view.dirty, [Slot::Udl]);
    other
        .execute(view.revision, Command::UninstallPack(id))
        .unwrap();
    r.fail(Command::Apply, ErrorKind::Changed);
    assert_eq!(r.disk.0.lock().unwrap().commits, 0);
    assert!(r.run(Command::Discard).view.packs.is_empty());
}

#[test]
fn live_hidden_and_double_key_records_survive_ordinary_edits() {
    let mut input = udp_bytes();
    input[12] = 42;
    input[40] = 0xfe;
    input[77] = 1;
    let mut table = udp::decode(&input).unwrap();
    input[77] = 0;
    input.splice(84..84, [97, 0, 0, 0]);
    input[70] = 20;
    input[72] = 36;
    input[24] = 122;
    table.rows.extend(udp::decode(&input).unwrap().rows);
    let raw = table.encode(None).unwrap().unwrap();
    let mut r = Rig::new(&[(Slot::Udp, raw.to_vec())]);
    let view = r.run(Command::Load).view;
    assert!(view.phrases.is_empty() && view.dirty.is_empty());
    r.run(Command::QuickAdd(phrase("a", "短语", 1)));
    let mut out = udp::decode(&r.read(Slot::Udp)).unwrap();
    out.rows.remove(0);
    let mut bytes = out.encode(None).unwrap().unwrap().to_vec();
    bytes[32..40].copy_from_slice(&raw[32..40]);
    assert_eq!(bytes, raw.as_ref());
}

#[test]
fn seed_once_deduplicate_cross_group_and_delete_last_phrase() {
    let mut r = Rig::new(&[(Slot::Udp, udp_bytes())]);
    let v = r.run(Command::Load).view;
    assert_eq!(v.phrase_groups.len(), 2);
    assert_eq!(v.phrase_groups[1].source, SourceKind::System);
    assert_eq!(v.phrase_groups[1].priority, 20);
    assert_eq!(v.phrase_groups[1].name, "系统原有短语");
    let p = r.preview(Target::Phrases, Format::MsDat, udp_bytes());
    let after = r.accept(p.token, false).view;
    assert!(after.dirty.is_empty());
    assert_eq!(after.phrase_groups[2].source, SourceKind::MsDat);
    assert_eq!(after.phrases.len(), 2);
    assert!(matches!(r.run(Command::Apply).detail, Detail::None));
    assert_eq!(r.disk.0.lock().unwrap().commits, 0);
    r.run(Command::UninstallPack(after.phrase_groups[2].id));
    r.run(Command::DeletePhrases(vec![v.phrases[0].id]));
    r.restart();
    let v = r.run(Command::Load).view;
    assert_eq!(v.dirty, [Slot::Udp]);
    assert!(v.phrases.is_empty());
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
    let group = v.phrases[0].group_id;
    let p = r.preview(Target::UpdatePack(group), Format::Text, "a=甲\na=丙");
    assert_eq!(p.conflicts, 1);
    let v2 = r
        .run(Command::AcceptImport {
            token: p.token,
            allow_ambiguous: false,
            policy: ConflictPolicy::Replace,
        })
        .view;
    assert_eq!(v2.phrases.len(), 1);
    assert_eq!(v2.phrases[0].group_id, group);
    assert_eq!(v2.phrases[0].phrase.text, "丙");
    assert_eq!(v2.phrase_groups[1].revision, 2);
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
        self.restart();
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
    r.fail(Command::QuickAdd(phrase("a", "一", 1)), ErrorKind::Busy);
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
fn pack_update_advances_revision_in_place() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let id = r.pack("A", "测试\tce shi");
    r.run(Command::Apply);
    let p = r.preview(Target::UpdatePack(id), Format::Rime, "银行\tyin hang");
    assert_eq!(r.accept(p.token, false).view.packs[0].revision, 2);
    r.run(Command::Apply);
    assert!(!r.live_words().contains_key("测试"));
    assert!(r.live_words().contains_key("银行"));
}

#[test]
fn unrelated_history_update_survives_udp_apply_and_refreshes_base() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let value = phrase("ms", "短语", 2);
    r.run(Command::PutPhrase {
        group: None,
        id: None,
        value: value.clone(),
    });
    r.replace(Slot::History, history());
    let reply = r.run(Command::Apply);
    assert_eq!(reply.view.history_bytes, Some(history().len() as u64));
    assert!(reply.view.dirty.is_empty());
    assert_eq!(r.read(Slot::History), history());
    assert_eq!(
        udp::decode(&r.read(Slot::Udp)).unwrap().rows[0].value,
        value
    );
    assert_eq!(r.run(Command::ClearHistory).view.dirty, [Slot::History]);
}

#[test]
fn independent_udp_edits_refresh_rows_after_pack_apply() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.pack("A", "测试\tce shi");
    r.replace(Slot::Udp, udp_bytes());
    let reply = r.run(Command::Apply);
    assert!(reply.view.phrases.is_empty());
    assert_eq!(reply.view.dirty, [Slot::Udp]);
    assert_eq!(r.read(Slot::Udp), udp_bytes());
    r.fail(Command::QuickAdd(phrase("a", "一", 1)), ErrorKind::Busy);
}

#[test]
fn corrupt_pending_recovery_blocks_load() {
    let mut r = Rig::new(&[(Slot::Udp, udp_bytes())]);
    r.run(Command::Load);
    let pending = r.root().join("pending.json");
    fs::write(&pending, b"invalid").unwrap();
    r.fail(Command::Load, ErrorKind::RecoveryRequired);
    assert!(pending.exists());
}

#[test]
fn pending_write_blocks_commands_and_invalid_generation_blocks_recovery() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.run(Command::QuickAdd(phrase("a", "一", 1)));
    r.disk.0.lock().unwrap().failure = Some(1);
    r.fail(
        Command::QuickAdd(phrase("b", "二", 1)),
        ErrorKind::RecoveryRequired,
    );
    r.fail(Command::Apply, ErrorKind::RecoveryRequired);
    let path = r.root().join("pending.json");
    let mut journal: serde_json::Value = store::read(&path).unwrap();
    journal["generation"] = 99.into();
    store::save(&path, &journal).unwrap();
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
        group: None,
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
    let reply = rig.accept(p.token, false);
    assert_eq!(reply.view.packs[0].words, 1);
    assert_eq!(reply.view.packs[0].contributed, 0);
    assert!(reply.view.dirty.is_empty());
    assert!(reply.warnings.iter().any(|w| w.contains("前 0 词")));
    assert_eq!(rig.read(Slot::Udl), bytes.as_ref());
}
#[test]
fn quick_add_normalizes_and_commits_immediately() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let reply = r.run(Command::QuickAdd(phrase(" ZTest ", "短语", 1)));
    assert!(reply.view.dirty.is_empty());
    assert_eq!(reply.view.phrases[0].phrase.code, "ztest");
    let Detail::Applied { report } = reply.detail else {
        panic!()
    };
    assert_eq!(report.reload, Reload::Pending);
    assert_eq!(
        udp::decode(&r.read(Slot::Udp)).unwrap().rows[0].value.code,
        "ztest"
    );
    assert!(!r.root().join("pending.json").exists());
}
#[test]
fn settings_persist_across_restart() {
    let mut r = Rig::new(&[]);
    let first = r.run(Command::Load).view;
    let settings = Settings {
        theme: Theme::Dark,
        ..Settings::default()
    };
    let view = r.run(Command::SaveSettings(settings.clone())).view;
    assert!(Arc::ptr_eq(&view.phrases, &first.phrases));
    r.restart();
    let view = r.run(Command::Load).view;
    assert_eq!(view.settings, settings);
}
#[test]
fn clearing_history_is_staged_until_apply() {
    let mut r = Rig::new(&[(Slot::History, history())]);
    assert_eq!(r.run(Command::Load).view.history_bytes, Some(5180));
    assert_eq!(r.run(Command::ClearHistory).view.dirty, [Slot::History]);
    assert_eq!(r.read(Slot::History), history());
    let reply = r.run(Command::Apply);
    assert!(matches!(reply.detail, Detail::Applied { .. }));
    assert!(reply.view.dirty.is_empty());
    assert_eq!(r.read(Slot::History).len(), 5120);
}
#[test]
fn mixed_failure_requires_explicit_recovery() {
    let mut r = Rig::new(&[(Slot::History, history())]);
    r.run(Command::Load);
    r.run(Command::ClearHistory);
    r.run(Command::PutPhrase {
        group: None,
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
fn completed_write_recovers_sqlite_ownership() {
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
fn changed_live_preimage_no_overwrite_and_quick_add_persists() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.disk.0.lock().unwrap().failure = Some(0);
    r.fail(Command::QuickAdd(phrase("a", "一", 1)), ErrorKind::Io);
    let v = r.run(Command::Discard).view;
    assert_eq!(v.dirty, [Slot::Udp]);
    assert_eq!(v.phrases.len(), 1);
    r.fail(Command::Load, ErrorKind::Busy);
    r.fail(Command::QuickAdd(phrase("b", "二", 1)), ErrorKind::Busy);
    r.replace(Slot::Udp, udp_bytes());
    r.fail(Command::Apply, ErrorKind::Changed);
    assert_eq!(r.read(Slot::Udp), udp_bytes());
    assert_eq!(r.run(Command::Discard).view.phrases.len(), 1);
}
#[test]
fn invalid_storage_schema_fails_closed() {
    let mut r = Rig::new(&[(Slot::Udp, udp_bytes())]);
    r.run(Command::Load);
    rusqlite::Connection::open(r.root().join("library.db"))
        .unwrap()
        .execute_batch("PRAGMA user_version=2")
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
    assert_eq!(rows[0].word.weight, Some(100));
    let p = r.preview(Target::Phrases, Format::Auto, "短语\tduanyu\t3");
    let stale = r.rev;
    r.run(Command::PutPhrase {
        group: None,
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
    assert_eq!(rows[1].word.syllables, ["ce", "shi"]);
    assert_eq!(rows[1].word.weight, Some(35));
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
fn export_staged_udl_and_preview_native_and_rime_files() {
    let mut r = Rig::new(&[(Slot::Udl, one())]);
    r.run(Command::Load);
    r.pack("A", "银行\tyin hang");
    let revision = r.rev;
    for (format, name) in [
        (Format::MsDat, "words.dat"),
        (Format::Text, "words.txt"),
        (Format::Rime, "words.tsv"),
    ] {
        let path = r.dir.join(name);
        let reply = r.run(Command::ExportUdl {
            format,
            path: path.clone(),
        });
        assert!(matches!(reply.detail, Detail::Exported(2)));
        assert_eq!(reply.view.revision, revision);
        assert_eq!(reply.view.dirty, [Slot::Udl]);
        assert!(reply.view.packs_dirty);
        if format == Format::Text {
            assert_eq!(fs::read_to_string(path).unwrap(), "测试\n银行\n");
            continue;
        }
        if format == Format::Rime {
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                "测试\tce shi\n银行\tyin hang\n"
            );
        }
        let Detail::Preview(p) = r
            .run(Command::PreviewImport(ImportRequest {
                path,
                format: Format::Auto,
                target: Target::NewPack("Round trip".into()),
            }))
            .detail
        else {
            panic!()
        };
        assert_eq!((p.accepted, p.rejected, p.ambiguous), (2, 0, 0));
        assert_eq!(p.sample, ["测试\tce shi", "银行\tyin hang"]);
        r.run(Command::CancelImport(p.token));
    }
    assert_eq!(r.read(Slot::Udl), one());
    assert_eq!(r.disk.0.lock().unwrap().commits, 0);
}

#[test]
fn export_udl_counts_only_active_rows_and_preserves_native_bytes() {
    let mut bytes = one();
    bytes[0x240b] = 0xaa;
    bytes[0x243b] = 0xee;
    let mut r = Rig::new(&[(Slot::Udl, bytes.clone())]);
    r.run(Command::Load);
    let path = r.dir.join("out");
    for format in [Format::MsDat, Format::Text, Format::Rime] {
        let reply = r.run(Command::ExportUdl {
            format,
            path: path.clone(),
        });
        assert!(matches!(reply.detail, Detail::Exported(0)));
        let out = fs::read(&path).unwrap();
        if format == Format::MsDat {
            assert_eq!(out, bytes);
        } else {
            assert!(out.is_empty());
        }
    }
}

#[test]
fn missing_udl_exports_a_valid_empty_native_file_without_canceling_preview() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    let p = r.preview(Target::NewPack("A".into()), Format::Rime, "测试\tce shi");
    let path = r.dir.join("empty.dat");
    let reply = r.run(Command::ExportUdl {
        path: path.clone(),
        format: Format::MsDat,
    });
    assert!(matches!(reply.detail, Detail::Exported(0)));
    assert!(
        udl::decode(&fs::read(path).unwrap())
            .unwrap()
            .rows
            .is_empty()
    );
    assert_eq!(r.accept(p.token, false).view.packs.len(), 1);
}

#[test]
fn export_udl_rejects_unsafe_paths_unsupported_formats_and_unreadable_data() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    for path in [r.root().join("library.db"), r.dir.join("ChsPinyinUDL.dat")] {
        r.fail(
            Command::ExportUdl {
                path,
                format: Format::MsDat,
            },
            ErrorKind::Denied,
        );
    }
    let path = r.dir.join("out");
    fs::write(&path, b"original").unwrap();
    for format in [Format::Auto, Format::Scel, Format::SogouText] {
        r.fail(
            Command::ExportUdl {
                path: path.clone(),
                format,
            },
            ErrorKind::Unsupported,
        );
    }
    r.replace(Slot::Udl, vec![1, 2, 3]);
    assert!(!r.run(Command::Load).view.capabilities[&Slot::Udl].readable);
    for format in [Format::MsDat, Format::Text, Format::Rime] {
        r.fail(
            Command::ExportUdl {
                path: path.clone(),
                format,
            },
            ErrorKind::Unsupported,
        );
    }
    assert_eq!(fs::read(path).unwrap(), b"original");
}

#[test]
fn export_formats_and_destination_restrictions() {
    let mut r = Rig::new(&[]);
    r.run(Command::Load);
    r.run(Command::PutPhrase {
        group: None,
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
        r.root().join("library.db"),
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
