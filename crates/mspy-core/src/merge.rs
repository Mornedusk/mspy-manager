use crate::{
    codec::{self, udl, udp},
    db::{Db, Owners, Ownership},
    *,
};
use std::collections::{HashMap, HashSet};

pub(crate) fn compile_udp(live: &udp::Table, phrases: &[PhraseRow]) -> Result<udp::Table> {
    let mut table = udp::Table::default();
    table.inherit_header(live);
    let mut existing = HashMap::new();
    let mut preserved = Vec::new();
    for row in &live.rows {
        if row.preserved() {
            preserved.push(row);
        } else {
            existing
                .entry((&row.value.code, &row.value.text))
                .or_insert(row);
        }
    }
    let mut seen = HashSet::new();
    let now = codec::now()?;
    for row in phrases.iter().filter(|r| r.enabled) {
        let p = &row.phrase;
        let key = (&p.code, &p.text);
        if !seen.insert(key) {
            continue;
        }
        let old = existing.get(&key).copied();
        let entry = match old {
            Some(old) if old.value == *p => {
                let mut copy = old.clone();
                copy.id = row.id;
                copy
            }
            _ => udp::create(row.id, p.clone(), old, now)?,
        };
        table.rows.push(entry);
    }
    // Native files require code order. Stable sort keeps partition priority
    // (then rank and row id) for every candidate with the same code.
    table.sort();
    if !preserved.is_empty() {
        // Avoid moving interleaved opaque rows just because the file was read.
        if table.rows.iter().map(|r| &r.value).eq(live
            .rows
            .iter()
            .filter(|r| !r.preserved())
            .map(|r| &r.value))
        {
            return Ok(live.clone());
        }
        table.rows.extend(preserved.into_iter().cloned());
        table.sort();
    }
    Ok(table)
}

// Only an unchanged, uniquely identifiable record that we emitted can be
// reclaimed. A missing managed key is a deletion, never an invitation to
// recreate it. Persist this evidence even when no native write is needed.
fn reconcile(owners: &mut Owners, rows: &[udl::Row]) -> usize {
    let mut seen = HashSet::new();
    let mut protected = 0;
    for row in rows {
        let own = owners.entry(row.key.clone()).or_default();
        if !row.active {
            own.suppressed = true;
        }
        if !seen.insert(&row.key)
            || own
                .emitted
                .as_ref()
                .is_none_or(|sha| *sha != store::digest(&row.raw))
        {
            own.user = true;
        }
    }
    for (key, own) in owners.iter_mut() {
        if !seen.contains(key) {
            own.suppressed = true;
        }
        if own.suppressed || own.user && own.emitted.is_some() {
            protected += 1;
        }
    }
    protected
}

pub(crate) struct Plan {
    pub bytes: Option<Bytes>,
    pub ownership: Owners,
    pub capacity_warning: Option<String>,
}

pub(crate) fn compile_udl(
    db: &Db<'_>,
    packs: &mut [Pack],
    live: Option<&Bytes>,
    warnings: &mut Vec<String>,
) -> Result<Plan> {
    let mut table = live
        .map(|b| udl::decode(b))
        .transpose()?
        .unwrap_or_default();
    if let Some(reason) = &table.reason {
        return Err(unsupported(reason));
    }
    let mut ownership = db.load_ownership()?;
    let original = ownership.clone();
    let protected = reconcile(&mut ownership, &table.rows);
    if ownership != original {
        db.save_ownership(&ownership)?;
    }
    if protected > 0 {
        warnings.push(format!("已保护 {protected} 个有学习或删除记录的词条"));
    }
    let mut managed = HashMap::new();
    table.rows.retain(|r| {
        let o = &ownership[&r.key];
        if o.user || o.suppressed {
            return true;
        }
        managed.insert(r.key.clone(), r.clone());
        false
    });
    ownership.retain(|_, o| o.user || o.suppressed);
    let headroom = udl::MAX - table.rows.len();
    let mut seen = HashSet::new();
    let mut selected = Vec::new();
    for pack in packs.iter_mut().filter(|p| p.enabled) {
        if selected.len() == headroom {
            break;
        }
        db.visit_keys(pack.id, |key, exclusive| {
            if !ownership.contains_key(&key) && seen.insert(key.clone()) {
                pack.contributed += usize::from(exclusive);
                selected.push(key);
            }
            selected.len() < headroom
        })?;
    }
    let n = selected.len();
    let total = if n == headroom {
        db.count_managed()?
    } else {
        n
    };
    let capacity_warning = (total > n).then(|| format!(
        "本地词库超出微软拼音 20,000 上限，已按分区优先级精选前 {n} 词写入（其余 {} 词安全保留在本地数据库）",
        total - n
    ));
    let now = codec::now()?;
    let mut changed = false;
    for key in selected {
        let row = match managed.remove(&key) {
            Some(row) => row,
            None => {
                changed = true;
                udl::Row::new(key, now)?
            }
        };
        ownership.insert(
            row.key.clone(),
            Ownership {
                emitted: Some(store::digest(&row.raw)),
                ..Ownership::default()
            },
        );
        table.rows.push(row);
    }
    // Keep the exact original timestamp, ordering, and padding on a no-op.
    let bytes = if !changed && managed.is_empty() {
        live.cloned()
    } else {
        table.rows.sort_by_key(|r| r.bucket);
        Some(table.encode(Some(now))?)
    };
    Ok(Plan {
        bytes,
        ownership,
        capacity_warning,
    })
}
