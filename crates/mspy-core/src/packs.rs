use crate::{codec::udl::Key, *};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Ownership {
    pub key: Key,
    pub owners: BTreeSet<PackId>,
    pub user: bool,
    pub emitted: Option<String>,
    pub suppressed: bool,
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub generation: u64,
    pub packs: BTreeMap<PackId, Pack>,
    pub hashes: BTreeMap<PackId, String>,
    pub ownership: Vec<Ownership>,
}
fn folder(root: &Path, id: PackId) -> PathBuf {
    root.join("packs").join(id.0.to_string())
}
fn payload(root: &Path, id: PackId, rev: u64) -> PathBuf {
    folder(root, id).join(format!("{rev}.jsonl"))
}
impl Manifest {
    pub fn load(root: &Path) -> Result<Self> {
        let m: Self = store::load(&root.join("manifest.json"))?;
        m.validate()?;
        Ok(m)
    }
    pub fn validate(&self) -> Result<()> {
        codec::check(self.packs.keys().eq(self.hashes.keys()))?;
        for (id, p) in &self.packs {
            codec::check(
                id.0 != 0
                    && *id == p.id
                    && p.revision > 0
                    && p.words <= codec::LIMIT
                    && p.contributed <= p.words,
            )?;
        }
        let mut keys = BTreeSet::new();
        for o in &self.ownership {
            codec::check(
                keys.insert(&o.key)
                    && (o.suppressed || !o.owners.is_empty())
                    && (o.user || o.suppressed || o.emitted.is_some())
                    && o.owners
                        .iter()
                        .all(|id| self.packs.get(id).is_some_and(|p| p.enabled)),
            )?;
            Key::from_word(&o.key.word()?)?;
        }
        Ok(())
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        store::save(&root.join("manifest.json"), self)
    }
    pub fn verify_payloads(&self, root: &Path) -> Result<()> {
        self.validate()?;
        for &id in self.packs.keys() {
            self.words(root, id)?;
        }
        Ok(())
    }
    pub fn list(&self) -> Arc<[Pack]> {
        self.packs.values().cloned().collect()
    }
    pub fn install(&mut self, root: &Path, target: &Target, words: &[Word]) -> Result<()> {
        if words.is_empty() {
            return Err(invalid("没有可导入的词条"));
        }
        store::dir(&root.join("packs"))?;
        let (id, name, enabled, mut rev) = match target {
            Target::NewPack(name) => {
                if name.trim().is_empty() || name.len() > 1024 {
                    return Err(invalid("词库名称无效"));
                }
                let mut id = PackId(store::millis()?.max(1));
                while self.packs.contains_key(&id) || folder(root, id).try_exists()? {
                    id.0 += 1;
                }
                (id, name.trim().to_owned(), true, 1)
            }
            Target::UpdatePack(id) => {
                let p = self.packs.get(id).ok_or_else(changed)?;
                (
                    *id,
                    p.name.clone(),
                    p.enabled,
                    p.revision.checked_add(1).ok_or_else(codec::bad)?,
                )
            }
            Target::Phrases => return Err(invalid("导入目标错误")),
        };
        store::dir(&folder(root, id))?;
        let mut buf = Vec::new();
        for w in words {
            buf.extend(store::serialize(w)?);
            buf.push(b'\n');
        }
        while !store::atomic_new(&payload(root, id, rev), &buf)? {
            rev = rev.checked_add(1).ok_or_else(codec::bad)?;
        }
        self.hashes.insert(id, store::digest(&buf));
        self.packs.insert(
            id,
            Pack {
                id,
                name,
                enabled,
                revision: rev,
                words: words.len(),
                contributed: 0,
            },
        );
        Ok(())
    }
    pub fn words(&self, root: &Path, id: PackId) -> Result<Vec<Word>> {
        let p = self.packs.get(&id).ok_or_else(changed)?;
        let path = payload(root, id, p.revision);
        store::regular(&root.join("packs"))?;
        store::regular(&folder(root, id))?;
        store::regular(&path)?;
        let bytes = store::bounded(&path, 256 * 1024 * 1024)?;
        if self.hashes.get(&id) != Some(&store::digest(&bytes)) {
            return Err(codec::bad());
        }
        let mut words = Vec::new();
        for line in bytes.split(|b| *b == b'\n').filter(|s| !s.is_empty()) {
            if line.len() > 4096 || words.len() >= codec::LIMIT {
                return Err(codec::bad());
            }
            let w: Word = store::parse(line)?;
            Key::from_word(&w)?;
            words.push(w);
        }
        codec::check(words.len() == p.words)?;
        Ok(words)
    }
}
