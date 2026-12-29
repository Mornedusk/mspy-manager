use crate::{
    codec::udl::Key,
    db::{Db, Owners, Ownership},
    *,
};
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
    generation: u64,
    ownership: Option<Vec<(Key, Ownership)>>,
}
pub(crate) fn recovery() -> Error {
    Error::new(
        ErrorKind::RecoveryRequired,
        "存在未完成的写入，请重新加载。若现场文件不一致，请保留日志并手动核对",
    )
}

impl Journal {
    fn finish(self, db: Db<'_>) -> Result<()> {
        if let Some(rows) = self.ownership {
            let count = rows.len();
            let owners: Owners = rows.into_iter().collect();
            if owners.len() != count {
                return Err(recovery());
            }
            db.save_ownership(&owners)?;
        }
        db.set_generation(self.generation.checked_add(1).ok_or_else(recovery)?)?;
        db.commit()
    }
}

// The profile lease covers recovery through journal removal. Publishing the
// generation and ownership in the same transaction makes replay idempotent
// even if the process dies after committing SQLite but before removing the file.
pub(crate) fn recover(root: &Path, db: Db<'_>, image: &Image) -> Result<()> {
    let path = root.join("pending.json");
    if !path.try_exists()? {
        return Ok(());
    }
    let journal: Journal = store::read(&path).map_err(|_| recovery())?;
    if journal.before.is_empty()
        || !journal.before.keys().eq(journal.after.keys())
        || journal.after.contains_key(&Slot::Udl) != journal.ownership.is_some()
    {
        return Err(recovery());
    }
    let generation = db.generation()?;
    let actual = fingerprints(
        &image
            .iter()
            .filter(|(s, _)| journal.before.contains_key(s))
            .map(|(s, b)| (*s, b.clone()))
            .collect(),
    );
    if actual == journal.after {
        if generation == journal.generation {
            journal.finish(db).map_err(|_| recovery())?;
        } else if journal.generation.checked_add(1) != Some(generation) {
            return Err(recovery());
        }
    } else if actual != journal.before || generation != journal.generation {
        return Err(recovery());
    }
    std::fs::remove_file(path)?;
    Ok(())
}

pub(crate) fn commit(
    root: &Path,
    db: Db<'_>,
    ime: &mut dyn LiveIme,
    base: &Image,
    changes: &Image,
    owners: &Owners,
) -> Result<(CommitReport, Image)> {
    let path = root.join("pending.json");
    if path.try_exists()? {
        return Err(recovery());
    }
    let mut before = Image::new();
    for &s in changes.keys() {
        before.insert(s, base.get(&s).ok_or_else(changed)?.clone());
    }
    let current = ime.read()?;
    if before.iter().any(|(s, b)| current.get(s) != Some(b)) {
        return Err(changed());
    }
    let journal = Journal {
        before: fingerprints(&before),
        after: fingerprints(changes),
        generation: db.generation()?,
        ownership: changes
            .contains_key(&Slot::Udl)
            .then(|| owners.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
    };
    store::save(&path, &journal)?;
    let report = match ime.commit(&current, changes) {
        Ok(report) => report,
        Err(e) => {
            let disk = ime.read().map_err(|_| recovery())?;
            if before.iter().all(|(s, b)| disk.get(s) == Some(b)) {
                fs::remove_file(&path).map_err(|_| recovery())?;
                return Err(e);
            }
            return Err(recovery());
        }
    };
    let disk = ime.read().map_err(|_| recovery())?;
    if changes.iter().any(|(s, b)| disk.get(s) != Some(b))
        || Slot::ALL.iter().any(|s| !disk.contains_key(s))
    {
        return Err(recovery());
    }
    journal.finish(db).map_err(|_| recovery())?;
    fs::remove_file(path).map_err(|_| recovery())?;
    Ok((report, disk))
}
