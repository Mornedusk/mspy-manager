use crate::{
    codec::{
        self,
        udl::{self, Key, Row, Table},
    },
    packs::{Manifest, Ownership},
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

fn decode(bytes: Option<&[u8]>) -> Result<Table> {
    bytes
        .map(udl::decode)
        .transpose()
        .map(Option::unwrap_or_default)
}

// Never infer ownership from the IME source/weight fields. A duplicate live
// key, changed tail, tombstone or missing row invalidates the deletion claim.
fn reconcile(manifest: &mut Manifest, table: &Table) -> usize {
    let mut live = HashMap::new();
    for r in &table.rows {
        live.entry(&r.key)
            .and_modify(|v| *v = None)
            .or_insert(Some(r));
    }
    let mut uncertain = 0;
    for own in &mut manifest.ownership {
        match live.get(&own.key) {
            None => own.suppressed = true,
            Some(None) => own.user = true,
            Some(Some(r)) if !r.active => own.suppressed = true,
            Some(Some(r)) if own.emitted.as_ref() != Some(&store::digest(&r.raw)) => {
                own.user = true
            }
            _ => {}
        }
        if own.suppressed || own.user && own.emitted.is_some() {
            uncertain += 1;
        }
    }
    uncertain
}
fn count_contributions(manifest: &mut Manifest) {
    for pack in manifest.packs.values_mut() {
        pack.contributed = 0;
    }
    for own in &manifest.ownership {
        if !own.user
            && !own.suppressed
            && own.owners.len() == 1
            && let Some(pack) = own.owners.first().and_then(|id| manifest.packs.get_mut(id))
        {
            pack.contributed += 1;
        }
    }
}
pub(crate) fn refresh(manifest: &mut Manifest, bytes: Option<&[u8]>) -> Result<usize> {
    let uncertain = reconcile(manifest, &decode(bytes)?);
    count_contributions(manifest);
    Ok(uncertain)
}

pub(crate) fn plan(
    root: &Path,
    base: &Manifest,
    desired: &mut Manifest,
    bytes: Option<&Bytes>,
) -> Result<Option<Bytes>> {
    let mut table = decode(bytes.map(AsRef::as_ref))?;
    if let Some(s) = &table.reason {
        return Err(unsupported(s));
    }
    desired.ownership.clone_from(&base.ownership);
    reconcile(desired, &table);
    let mut ownership: BTreeMap<_, _> = std::mem::take(&mut desired.ownership)
        .into_iter()
        .map(|mut o| {
            o.owners.clear();
            (o.key.clone(), o)
        })
        .collect();
    let mut existing = HashMap::new();
    for row in &table.rows {
        existing
            .entry(row.key.clone())
            .and_modify(|active| *active = false)
            .or_insert(row.active);
    }
    let mut new = Vec::new();
    for (&id, p) in &desired.packs {
        if !p.enabled {
            continue;
        }
        for word in desired.words(root, id)? {
            let key = Key::from_word(&word)?;
            let active = existing.get(&key).copied();
            let own = ownership.entry(key.clone()).or_insert_with(|| Ownership {
                key: key.clone(),
                user: active.is_some(),
                emitted: None,
                suppressed: active == Some(false),
                owners: BTreeSet::new(),
            });
            if !own.owners.insert(id) || own.suppressed || own.user {
                continue;
            }
            if active.is_none() && own.owners.len() == 1 {
                new.push(key);
                if new.len() > udl::MAX {
                    return Err(invalid("词库超过 20,000 条上限"));
                }
            }
        }
    }
    // A disabled or uninstalled pack is absent from the desired union.
    // Verify its previous immutable payload too before trusting a removal.
    let mut removals = BTreeSet::new();
    let mut verify = BTreeMap::<PackId, BTreeSet<&Key>>::new();
    for old in &base.ownership {
        if ownership
            .get(&old.key)
            .is_some_and(|o| o.owners.is_empty() && !o.user && !o.suppressed)
        {
            for id in &old.owners {
                verify.entry(*id).or_default().insert(&old.key);
            }
            if !old.owners.is_empty() {
                removals.insert(&old.key);
            }
        }
    }
    for (id, mut expected) in verify {
        for word in base.words(root, id)? {
            expected.remove(&Key::from_word(&word)?);
        }
        codec::check(expected.is_empty())?;
    }
    let original = table.rows.len();
    table.rows.retain(|r| !removals.contains(&r.key));
    let changed = original != table.rows.len() || !new.is_empty();
    if table.rows.len() + new.len() > udl::MAX {
        return Err(invalid("超出 20,000 条容量（含已删除项），未移除用户词条"));
    }
    let time = codec::now()?;
    for key in new {
        let row = Row::new(key, time)?;
        ownership.get_mut(&row.key).ok_or_else(codec::bad)?.emitted = Some(store::digest(&row.raw));
        table.rows.push(row);
    }
    desired.ownership = ownership
        .into_values()
        .filter(|o| !o.owners.is_empty() || o.suppressed)
        .collect();
    count_contributions(desired);
    if !changed {
        return Ok(bytes.cloned());
    }
    table.rows.sort_by_key(|r| r.bucket);
    table.encode(Some(time)).map(Some)
}
