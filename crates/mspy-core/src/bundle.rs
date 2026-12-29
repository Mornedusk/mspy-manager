use crate::{
    codec::{self, udp},
    db::Db,
    *,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

const BUNDLE_KIND: &str = "mspy-bundle";
const BUNDLE_LIMIT: u64 = 128 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Document<T> {
    schema: u32,
    data: T,
}
#[derive(Serialize, Deserialize)]
struct Group {
    #[serde(default = "phrase_kind")]
    kind: PartitionKind,
    name: String,
    source: SourceKind,
    builtin: bool,
    enabled: bool,
    priority: i32,
    phrases: Vec<Phrase>,
}
#[derive(Serialize, Deserialize)]
struct Dictionary {
    #[serde(default = "dict_kind")]
    kind: PartitionKind,
    name: String,
    source: SourceKind,
    enabled: bool,
    priority: i32,
    words: Vec<Word>,
}
#[derive(Serialize, Deserialize)]
struct Bundle {
    kind: String,
    phrase_groups: Vec<Group>,
    packs: Vec<Dictionary>,
    settings: Settings,
}
#[derive(Deserialize)]
struct Legacy {
    kind: String,
    phrases: Vec<Phrase>,
    packs: Vec<LegacyPack>,
    settings: Settings,
}
#[derive(Deserialize)]
struct LegacyPack {
    name: String,
    enabled: bool,
    words: Vec<Word>,
}

fn phrase_kind() -> PartitionKind {
    PartitionKind::Phrase
}
fn dict_kind() -> PartitionKind {
    PartitionKind::Dict
}

fn read(path: &Path, builtin: &Pack) -> Result<Bundle> {
    #[derive(Deserialize)]
    struct Version {
        schema: u32,
    }
    store::regular(path)?;
    let bytes = store::bounded(path, BUNDLE_LIMIT)?;
    let version: Version = serde_json::from_slice(&bytes).map_err(|_| codec::bad())?;
    let bundle = match version.schema {
        2 => {
            serde_json::from_slice::<Document<Bundle>>(&bytes)
                .map_err(|_| codec::bad())?
                .data
        }
        1 => {
            let legacy: Legacy = store::parse(&bytes)?;
            Bundle {
                kind: legacy.kind,
                phrase_groups: vec![Group {
                    kind: PartitionKind::Phrase,
                    name: builtin.name.clone(),
                    source: SourceKind::Manual,
                    builtin: true,
                    enabled: builtin.enabled,
                    priority: builtin.priority,
                    phrases: legacy.phrases,
                }],
                packs: legacy
                    .packs
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| Dictionary {
                        kind: PartitionKind::Dict,
                        name: p.name,
                        source: SourceKind::Manual,
                        enabled: p.enabled,
                        priority: (i as i32 + 1) * 10,
                        words: p.words,
                    })
                    .collect(),
                settings: legacy.settings,
            }
        }
        _ => return Err(unsupported("不支持的迁移包版本")),
    };
    if bundle.kind != BUNDLE_KIND
        || bundle
            .phrase_groups
            .iter()
            .any(|g| g.kind != PartitionKind::Phrase || g.builtin && g.source != SourceKind::Manual)
        || bundle.packs.iter().any(|p| p.kind != PartitionKind::Dict)
    {
        return Err(invalid("不是有效的 MSPY 迁移包文件"));
    }
    Ok(bundle)
}

fn phrases_by_group(db: &Db<'_>) -> Result<HashMap<PackId, Vec<Phrase>>> {
    let mut groups = HashMap::<_, Vec<_>>::new();
    for row in db.list_all_phrases()? {
        groups.entry(row.group_id).or_default().push(row.phrase);
    }
    Ok(groups)
}
fn words(db: &Db<'_>, id: PackId) -> Result<Vec<Word>> {
    Ok(db
        .list_dict_words(id)?
        .into_iter()
        .map(|r| r.word)
        .collect())
}
pub(crate) fn export(root: &Path, path: &Path, db: &Db<'_>) -> Result<usize> {
    store::external(root, path)?;
    let mut grouped = phrases_by_group(db)?;
    let mut total = 0;
    let mut phrase_groups = Vec::new();
    for p in db.list_partitions(PartitionKind::Phrase)? {
        total += p.words;
        phrase_groups.push(Group {
            kind: p.kind,
            name: p.name,
            source: p.source,
            builtin: p.builtin,
            enabled: p.enabled,
            priority: p.priority,
            phrases: grouped.remove(&p.id).unwrap_or_default(),
        });
    }
    let mut packs = Vec::new();
    for p in db.list_partitions(PartitionKind::Dict)? {
        packs.push(Dictionary {
            kind: p.kind,
            name: p.name,
            source: p.source,
            enabled: p.enabled,
            priority: p.priority,
            words: words(db, p.id)?,
        });
    }
    total += packs.len();
    let doc = Document {
        schema: 2,
        data: Bundle {
            kind: BUNDLE_KIND.to_owned(),
            phrase_groups,
            packs,
            settings: db.settings()?,
        },
    };
    let bytes = serde_json::to_vec(&doc).map_err(|_| codec::bad())?;
    if bytes.len() as u64 > BUNDLE_LIMIT {
        return Err(invalid("迁移包超过 128 MiB 大小上限"));
    }
    store::atomic(path, &bytes)?;
    Ok(total)
}

pub(crate) fn import(path: &Path, db: &Db<'_>, warnings: &mut Vec<String>) -> Result<Detail> {
    let groups = db.list_partitions(PartitionKind::Phrase)?;
    let mut existing = phrases_by_group(db)?;
    let local_builtin = groups
        .iter()
        .find(|p| p.builtin)
        .ok_or_else(changed)?
        .clone();
    let bundle = read(path, &local_builtin)?;
    let builtin = local_builtin.id;
    let mut names: Vec<_> = groups
        .into_iter()
        .filter(|p| !p.builtin)
        .map(|p| (p.id, p.name))
        .collect();
    let mut added = 0;
    let mut skipped = 0;
    let mut restored_builtin = false;
    for mut group in bundle.phrase_groups {
        for value in &mut group.phrases {
            *value = udp::normalize(value.clone())?;
        }
        group
            .phrases
            .sort_by(|a, b| a.code.cmp(&b.code).then(a.rank.cmp(&b.rank)));
        if group.builtin {
            if restored_builtin {
                return Err(invalid("迁移包包含多个内置分区"));
            }
            restored_builtin = true;
            let local = existing
                .get(&builtin)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let mut exact = HashSet::new();
            let mut positions = HashSet::new();
            for p in local {
                exact.insert((&p.code, &p.text));
                positions.insert((&p.code, p.rank));
            }
            let mut append = Vec::new();
            for p in &group.phrases {
                if !exact.insert((&p.code, &p.text)) {
                    continue;
                }
                if !positions.insert((&p.code, p.rank)) {
                    skipped += 1;
                    continue;
                }
                append.push(p.clone());
            }
            db.insert_phrases(builtin, &append)?;
            added += append.len();
            if local_builtin.name != group.name {
                db.rename_partition(builtin, &group.name)?;
            }
            if local_builtin.priority != group.priority {
                db.set_priority(builtin, group.priority)?;
            }
            if local_builtin.enabled != group.enabled {
                db.set_partition_enabled(builtin, group.enabled)?;
            }
        } else {
            if names.iter().any(|(id, name)| {
                name == group.name.trim()
                    && existing.get(id).map(Vec::as_slice).unwrap_or_default() == group.phrases
            }) {
                continue;
            }
            let id = db.create_partition(PartitionKind::Phrase, &group.name, group.source)?;
            db.set_priority(id, group.priority)?;
            db.set_partition_enabled(id, group.enabled)?;
            db.insert_phrases(id, &group.phrases)?;
            added += group.phrases.len();
            existing.insert(id, group.phrases);
            names.push((id, group.name.trim().to_owned()));
        }
    }
    if skipped != 0 {
        warnings.push(format!(
            "迁移包中有 {skipped} 条短语与本机已有编码位次冲突，已保留本机短语"
        ));
    }
    let mut packs = 0;
    let mut existing: Vec<_> = db
        .list_partitions(PartitionKind::Dict)?
        .into_iter()
        .map(|p| (p.id, p.name, p.words))
        .collect();
    'dict: for mut pack in bundle.packs {
        pack.words.sort_by_key(|w| std::cmp::Reverse(w.weight));
        for (id, name, size) in &existing {
            if name == pack.name.trim()
                && *size == pack.words.len()
                && words(db, *id)? == pack.words
            {
                continue 'dict;
            }
        }
        let id = db.create_partition(PartitionKind::Dict, &pack.name, pack.source)?;
        db.set_priority(id, pack.priority)?;
        db.set_partition_enabled(id, pack.enabled)?;
        db.insert_words(id, &pack.words)?;
        packs += 1;
        existing.push((id, pack.name.trim().to_owned(), pack.words.len()));
    }
    db.save_settings(&bundle.settings)?;
    Ok(Detail::BundleImported {
        phrases: added,
        packs,
    })
}
