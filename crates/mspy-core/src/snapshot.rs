use crate::{codec, packs::Manifest, *};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Fingerprint {
    size: u64,
    sha256: String,
}
type Digests = BTreeMap<Slot, Option<Fingerprint>>;
fn fingerprints(image: &Image) -> Digests {
    image
        .iter()
        .map(|(s, b)| {
            (
                *s,
                b.as_ref().map(|a| Fingerprint {
                    size: a.len() as u64,
                    sha256: store::digest(a),
                }),
            )
        })
        .collect()
}
#[derive(Serialize, Deserialize)]
struct Record {
    info: Snapshot,
    automatic: bool,
    files: Digests,
    ownership: Option<Manifest>,
}
fn folder(root: &Path, id: SnapshotId) -> PathBuf {
    root.join("snapshots").join(id.0.to_string())
}
fn slot_path(dir: &Path, s: Slot) -> PathBuf {
    dir.join(format!("{s:?}.bin").to_ascii_lowercase())
}
fn record(root: &Path, id: SnapshotId) -> Result<Record> {
    let dir = folder(root, id);
    store::regular(&root.join("snapshots"))?;
    store::regular(&dir)?;
    let data: Record = store::read(&dir.join("manifest.json"))?;
    codec::check(
        data.info.id == id
            && data
                .files
                .keys()
                .copied()
                .eq(data.info.slots.iter().copied())
            && data.files.contains_key(&Slot::Udl) == data.ownership.is_some(),
    )?;
    Ok(data)
}
pub(crate) fn capture(
    root: &Path,
    label: String,
    automatic: bool,
    image: &Image,
    manifest: &Manifest,
) -> Result<Snapshot> {
    if label.len() > 4096 {
        return Err(invalid("快照名称过长"));
    }
    let time = store::millis()?;
    store::dir(&root.join("snapshots"))?;
    let mut id = SnapshotId(time.max(1));
    loop {
        match fs::create_dir(folder(root, id)) {
            Ok(()) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => id.0 += 1,
            Err(e) => return Err(e.into()),
        }
    }
    let dir = folder(root, id);
    let files = fingerprints(image);
    let info = Snapshot {
        id,
        unix_ms: time,
        label,
        slots: image.keys().copied().collect(),
        bytes: image.values().flatten().map(|b| b.len() as u64).sum(),
    };
    for (&slot, b) in image {
        if let Some(bytes) = b {
            let path = slot_path(&dir, slot);
            store::atomic(&path, bytes)?;
            codec::check(store::bounded(&path, bytes.len() as u64)? == bytes.as_ref())?;
        }
    }
    let ownership = if image.contains_key(&Slot::Udl) {
        manifest.verify_payloads(root)?;
        Some(manifest.clone())
    } else {
        None
    };
    store::save(
        &dir.join("manifest.json"),
        &Record {
            info: info.clone(),
            automatic,
            files,
            ownership,
        },
    )?;
    let verified = record(root, id)?;
    codec::check(
        verified.files == fingerprints(image)
            && verified.ownership.as_ref() == image.contains_key(&Slot::Udl).then_some(manifest),
    )?;
    Ok(info)
}
pub(crate) fn restore(root: &Path, id: SnapshotId) -> Result<(Image, Option<Manifest>)> {
    let data = record(root, id)?;
    let mut image = Image::new();
    for (&s, f) in &data.files {
        let bytes = if let Some(expected) = f {
            codec::check(expected.size <= i32::MAX as u64)?;
            let path = slot_path(&folder(root, id), s);
            store::regular(&path)?;
            Some(store::bounded(&path, expected.size)?.into())
        } else {
            None
        };
        image.insert(s, bytes);
    }
    codec::check(fingerprints(&image) == data.files)?;
    if let Some(m) = &data.ownership {
        m.verify_payloads(root)?;
    }
    Ok((image, data.ownership))
}

pub(crate) fn list(
    root: &Path,
    keep: Option<u16>,
    protected: Option<SnapshotId>,
    warnings: &mut Vec<String>,
) -> Result<Arc<[Snapshot]>> {
    let pending = pending(root)?.map(|j| j.backup);
    let preserve = |id| Some(id) == protected || Some(id) == pending;
    let parent = root.join("snapshots");
    store::dir(&parent)?;
    let mut records = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let Ok(n) = entry.file_name().to_string_lossy().parse::<u64>() else {
            continue;
        };
        if entry.file_name() != n.to_string().as_str() {
            continue;
        }
        let id = SnapshotId(n);
        match record(root, id) {
            Ok(data) => records.push((data.info, data.automatic)),
            Err(_) if Some(id) == pending => return Err(recovery()),
            Err(e) if Some(id) == protected => return Err(e),
            Err(e) => warnings.push(format!("已跳过无法读取的历史快照 {n}：{e}")),
        }
    }
    records.sort_by_key(|(s, _)| std::cmp::Reverse((s.unix_ms, s.id)));
    let mut out = Vec::new();
    // Reserve space for protected backups before considering timestamps.
    let mut count = records
        .iter()
        .filter(|(s, auto)| *auto && preserve(s.id))
        .count();
    for (s, auto) in records {
        if !auto || preserve(s.id) {
            out.push(s);
            continue;
        }
        count += 1;
        if keep.is_some_and(|n| count > usize::from(n.max(1))) {
            // Delete only known payloads within this verified numeric directory.
            let dir = folder(root, s.id);
            fs::remove_file(dir.join("manifest.json"))?;
            for &slot in &s.slots {
                let path = slot_path(&dir, slot);
                if path.try_exists()? {
                    fs::remove_file(path)?;
                }
            }
            fs::remove_dir(dir)?;
        } else {
            out.push(s);
        }
    }
    Ok(out.into())
}

#[derive(Serialize, Deserialize)]
struct Journal {
    backup: SnapshotId,
    before: Digests,
    after: Digests,
    old: Manifest,
    staged: Manifest,
}
pub(crate) fn recovery() -> Error {
    Error::new(
        ErrorKind::RecoveryRequired,
        "存在未完成的写入，请重新加载。若现场文件不一致，请保留快照和日志并手动核对",
    )
}
fn pending(root: &Path) -> Result<Option<Journal>> {
    let path = root.join("pending.json");
    if !path.try_exists()? {
        return Ok(None);
    }
    let j: Journal = store::read(&path).map_err(|_| recovery())?;
    if j.old.generation.checked_add(1) != Some(j.staged.generation)
        || j.before.is_empty()
        || !j.before.keys().eq(j.after.keys())
        || record(root, j.backup).map_err(|_| recovery())?.files != j.before
    {
        return Err(recovery());
    }
    j.old.validate().map_err(|_| recovery())?;
    j.staged.validate().map_err(|_| recovery())?;
    Ok(Some(j))
}
pub(crate) fn recover(root: &Path, image: &Image) -> Result<()> {
    let Some(j) = pending(root)? else {
        return Ok(());
    };
    let current = Manifest::load(root)?;
    let disk: Image = image
        .iter()
        .filter(|(s, _)| j.before.contains_key(s))
        .map(|(s, b)| (*s, b.clone()))
        .collect();
    let actual = fingerprints(&disk);
    if current != j.old && current != j.staged {
        return Err(recovery());
    }
    if j.before == j.after {
        if actual != j.before {
            return Err(recovery());
        }
        // A metadata-only commit is published by the atomic manifest rename.
    } else if actual == j.after {
        if j.after.contains_key(&Slot::Udl) {
            j.staged.verify_payloads(root).map_err(|_| recovery())?;
        }
        if current != j.staged {
            j.staged.save(root)?;
        }
    } else if actual != j.before || current != j.old {
        return Err(recovery());
    }
    fs::remove_file(root.join("pending.json"))?;
    Ok(())
}

pub(crate) fn commit(
    root: &Path,
    ime: &mut dyn LiveIme,
    base: &Image,
    changes: &Image,
    old: &Manifest,
    staged: &Manifest,
    label: &str,
) -> Result<(Snapshot, CommitReport, Image)> {
    let path = root.join("pending.json");
    if path.try_exists()? {
        return Err(recovery());
    }
    if Manifest::load(root)? != *old {
        return Err(changed());
    }
    staged.validate()?;
    let mut before = Image::new();
    for &s in changes.keys() {
        before.insert(s, base.get(&s).ok_or_else(changed)?.clone());
    }
    if staged.packs != old.packs || staged.ownership != old.ownership {
        before.insert(Slot::Udl, base.get(&Slot::Udl).ok_or_else(changed)?.clone());
    }
    let current = ime.read()?;
    if before.iter().any(|(s, b)| current.get(s) != Some(b)) {
        return Err(changed());
    }
    if before.contains_key(&Slot::Udl) {
        staged.verify_payloads(root)?;
    }
    let backup = capture(root, label.to_owned(), true, &before, old)?;
    let mut after = before.clone();
    after.extend(changes.clone());
    let journal = Journal {
        backup: backup.id,
        before: fingerprints(&before),
        after: fingerprints(&after),
        old: old.clone(),
        staged: staged.clone(),
    };
    store::save(&path, &journal)?;
    let report = if changes.is_empty() {
        CommitReport {
            reload: Reload::Unavailable,
            warning: Some("仅更新词库归属，无需重载输入法".into()),
        }
    } else {
        match ime.commit(&current, changes) {
            Ok(report) => report,
            Err(e) => {
                let disk = ime.read().map_err(|_| recovery())?;
                if before.iter().all(|(s, b)| disk.get(s) == Some(b)) {
                    fs::remove_file(&path).map_err(|_| recovery())?;
                    return Err(e);
                }
                return Err(recovery());
            }
        }
    };
    let mut disk = ime.read().map_err(|_| recovery())?;
    if !after.iter().all(|(s, b)| disk.get(s) == Some(b))
        || Slot::ALL.iter().any(|s| !disk.contains_key(s))
    {
        return Err(recovery());
    }
    staged.save(root).map_err(|_| recovery())?;
    fs::remove_file(path).map_err(|_| recovery())?;
    disk.extend(after);
    Ok((backup, report, disk))
}
