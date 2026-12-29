use crate::{packs::Manifest, *};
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
struct Journal {
    before: Digests,
    after: Digests,
    old: Manifest,
    staged: Manifest,
}
pub(crate) fn recovery() -> Error {
    Error::new(
        ErrorKind::RecoveryRequired,
        "存在未完成的写入，请重新加载。若现场文件不一致，请保留日志并手动核对",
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
) -> Result<(CommitReport, Image)> {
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
        old.verify_payloads(root)?;
        staged.verify_payloads(root)?;
    }
    let mut after = before.clone();
    after.extend(changes.clone());
    let journal = Journal {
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
    Ok((report, disk))
}
