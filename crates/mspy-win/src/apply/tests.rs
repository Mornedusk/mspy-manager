use super::*;
use mspy_core::Slot::{self, *};

struct Fixture(PathBuf);

#[test]
fn writer_mutex_excludes_other_threads_and_releases() {
    for namespace in ["Local", "Global"] {
        let name = format!(
            r"{namespace}\MSPY.Manager.Write.Test.{:?}",
            GUID::new().unwrap()
        );
        let first = WriteLock::acquire(&name).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                assert!(matches!(WriteLock::acquire(&name),Err(e) if e.kind==ErrorKind::Busy))
            });
        });
        drop(first);
        assert!(WriteLock::acquire(&name).is_ok());
    }
}

#[test]
fn pin_keeps_directory_from_being_swapped() {
    let f = Fixture::new();
    let dir = f.0.join("profile");
    fs::create_dir(&dir).unwrap();
    let ime = WindowsLiveIme::from_dir(dir.clone());
    let pins = ime.pin().unwrap();
    let moved = f.0.join("renamed");
    assert!(fs::rename(&dir, &moved).is_err());
    drop(pins);
    fs::rename(&dir, &moved).unwrap();
}
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("mspy-win-{:?}", GUID::new().unwrap()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self, slot: Slot) -> PathBuf {
        self.0.join(filename(slot))
    }
    fn ime(&self) -> WindowsLiveIme {
        WindowsLiveIme::from_dir(self.0.clone())
    }
    fn count(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn data(b: &[u8]) -> Option<Bytes> {
    Some(Bytes::from(b))
}
#[test]
fn complete_read_and_fixed_names() {
    let f = Fixture::new();
    let mut ime = f.ime();
    let initial = ime.read().unwrap();
    assert_eq!(initial.len(), 5);
    assert!(initial.values().all(Option::is_none));
    let files = [
        (Udp, "ChsPinyinEUDPv1.lex"),
        (Udl, "ChsPinyinUDL.dat"),
        (Pinned, "ChsPinyinPinnedCands.dat"),
        (Deleted, "ChsPinyinDeletedCands.dat"),
        (History, "ChsPinyinIH.dat"),
    ];
    for (i, (_, name)) in files.iter().enumerate() {
        fs::write(f.0.join(name), [i as u8, 0, 255]).unwrap();
    }
    let image = ime.read().unwrap();
    for (i, (slot, _)) in files.iter().enumerate() {
        assert_eq!(image[slot], data(&[i as u8, 0, 255]));
    }
}

#[test]
fn create_replace_delete_and_advance_mtime() {
    let f = Fixture::new();
    let mut ime = f.ime();
    fs::write(f.path(History), b"preserve").unwrap();
    let original = ime.read().unwrap();
    let mut snapshot = original.clone();
    let mut time = 0;
    for bytes in [b"one".as_slice(), b"two", b"three"] {
        let desired = Image::from([(Udp, data(bytes))]);
        let result = ime.commit(&snapshot, &desired).unwrap();
        assert!(result.warning.is_none());
        snapshot = ime.read().unwrap();
        assert_eq!(snapshot[&Udp], data(bytes));
        assert_eq!(snapshot[&History], original[&History]);
        let next = fs::metadata(f.path(Udp)).unwrap().last_write_time();
        assert!(next >= time + TWO_SECONDS);
        time = next;
        assert_eq!(f.count(), 2);
    }
    ime.commit(&snapshot, &Image::from([(Udp, None)])).unwrap();
    assert_eq!(ime.read().unwrap(), original);
    assert_eq!(f.count(), 1);
}

#[test]
fn stale_preimages_rejected_before_first_write() {
    let f = Fixture::new();
    let mut ime = f.ime();
    let expected = ime.read().unwrap();
    let changes = Image::from([(Udp, data(b"first")), (Udl, data(b"second"))]);
    fs::write(f.path(Udl), b"external").unwrap();
    assert_eq!(
        ime.commit(&expected, &changes).unwrap_err().kind,
        ErrorKind::Changed
    );
    let old = ime.read().unwrap();
    fs::write(f.path(Udl), b"other").unwrap();
    assert_eq!(
        ime.commit(&old, &changes).unwrap_err().kind,
        ErrorKind::Changed
    );
    assert_eq!(fs::read(f.path(Udl)).unwrap(), b"other");
    assert_eq!(f.count(), 1);
    assert_eq!(
        ime.commit(&Image::new(), &changes).unwrap_err().kind,
        ErrorKind::Changed
    );
}

#[test]
fn pending_settings_merge_blocks_udl_before_any_publication() {
    let f = Fixture::new();
    let mut ime = f.ime();
    fs::write(f.path(Udl), b"live").unwrap();
    let expected = ime.read().unwrap();
    fs::write(f.0.join("ChsPinyinUDL_Setting.dat"), b"pending").unwrap();
    ime.after_publish = Some(|_| panic!("published before UDL preflight"));
    let changes = Image::from([(Udp, data(b"first")), (Udl, data(b"second"))]);
    let err = ime.commit(&expected, &changes).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Busy);
    assert_eq!(ime.read().unwrap(), expected);
    assert_eq!(f.count(), 2);
}

#[test]
fn native_backup_must_match_live_udl() {
    let f = Fixture::new();
    let mut ime = f.ime();
    let backup = f.0.join("ChsPinyinUDL.dat.bak");
    fs::write(f.path(Udl), b"live").unwrap();
    let expected = ime.read().unwrap();
    let changes = Image::from([(Udl, data(b"new"))]);
    fs::write(&backup, b"diff").unwrap();
    let err = ime.commit(&expected, &changes).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Changed);
    assert_eq!(ime.read().unwrap(), expected);
    assert_eq!(fs::read(&backup).unwrap(), b"diff");

    fs::write(&backup, b"live").unwrap();
    ime.commit(&expected, &changes).unwrap();
    assert_eq!(fs::read(f.path(Udl)).unwrap(), b"new");
    assert_eq!(fs::read(&backup).unwrap(), b"live");
}

#[test]
fn settings_merge_started_after_preflight_rolls_back_earlier_slot() {
    let f = Fixture::new();
    let mut ime = f.ime();
    let expected = ime.read().unwrap();
    ime.after_publish = Some(|path| {
        fs::write(path.with_file_name("ChsPinyinUDL_Setting.dat"), b"pending").unwrap();
    });
    let changes = Image::from([(Udp, data(b"first")), (Udl, data(b"second"))]);
    assert_eq!(
        ime.commit(&expected, &changes).unwrap_err().kind,
        ErrorKind::Busy
    );
    assert_eq!(ime.read().unwrap(), expected);
    assert_eq!(f.count(), 1);
}

#[test]
fn oversized_slot_is_rejected() {
    let f = Fixture::new();
    File::create(f.path(History))
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(f.ime().read().unwrap_err().kind, ErrorKind::BadFormat);
}

#[test]
fn sharing_violation_is_not_absence() {
    let f = Fixture::new();
    let _held = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(f.path(Udl))
        .unwrap();
    let err = f.ime().read().unwrap_err();
    assert_eq!(err.os_code, Some(32));
    assert_eq!(err.kind, ErrorKind::Busy);
}
#[test]
fn missing_directory_and_non_files_fail_closed() {
    let f = Fixture::new();
    let absent = f.0.join("missing");
    let mut ime = WindowsLiveIme::from_dir(absent.clone());
    assert!(ime.read().is_err());
    assert!(!absent.exists());
    fs::create_dir(f.path(Udp)).unwrap();
    assert!(f.ime().check_profile().is_err());
    assert!(f.ime().read().is_err());
}

#[test]
fn partial_failure_compensates_creation_replacement_and_removal() {
    let f = Fixture::new();
    let mut ime = f.ime();
    fs::write(f.path(Udl), b"old").unwrap();
    fs::write(f.path(Pinned), b"restore").unwrap();
    fs::write(f.path(History), b"locked").unwrap();
    // Reads succeed through preflight but a real ReplaceFileW on the fourth
    // edit fails because this reader doesn't share DELETE access.
    let _held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(f.path(History))
        .unwrap();
    let expected = ime.read().unwrap();
    let changes = Image::from([
        (Udp, data(b"created")),
        (Udl, data(b"replaced")),
        (Pinned, None),
        (History, data(b"fails")),
    ]);
    let err = ime.commit(&expected, &changes).unwrap_err();
    assert_ne!(err.kind, ErrorKind::RecoveryRequired);
    assert!(err.os_code.is_some());
    assert_eq!(ime.read().unwrap(), expected);
    assert_eq!(f.count(), 3);
}

#[test]
fn partial_failure_preserves_external_edit_and_backup() {
    let f = Fixture::new();
    let mut ime = f.ime();
    fs::write(f.path(Udp), b"original").unwrap();
    fs::write(f.path(Udl), b"locked").unwrap();
    let expected = ime.read().unwrap();
    let _held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(f.path(Udl))
        .unwrap();
    ime.after_publish = Some(|path| fs::write(path, b"external").unwrap());
    let changes = Image::from([(Udp, data(b"new")), (Udl, data(b"fails"))]);
    assert_eq!(
        ime.commit(&expected, &changes).unwrap_err().kind,
        ErrorKind::RecoveryRequired
    );
    assert_eq!(fs::read(f.path(Udp)).unwrap(), b"external");
    assert_eq!(fs::read(f.path(Udl)).unwrap(), b"locked");
    assert_eq!(f.count(), 3);
    assert!(
        fs::read_dir(&f.0)
            .unwrap()
            .any(|file| fs::read(file.unwrap().path()).unwrap() == b"original")
    );
}
