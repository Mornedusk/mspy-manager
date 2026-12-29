use crate::{
    codec::{self, udl::Key, udp},
    packs::Manifest,
    *,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

const BUNDLE_KIND: &str = "mspy-bundle";
const BUNDLE_LIMIT: u64 = 128 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct BundlePack {
    name: String,
    enabled: bool,
    words: Vec<Word>,
}

#[derive(Serialize, Deserialize)]
struct Bundle {
    kind: String,
    phrases: Vec<Phrase>,
    packs: Vec<BundlePack>,
    settings: Settings,
}

pub(crate) fn export(
    root: &Path,
    path: &Path,
    table: &udp::Table,
    manifest: &Manifest,
    settings: &Settings,
) -> Result<usize> {
    store::external(root, path)?;
    let phrases: Vec<Phrase> = table
        .rows
        .iter()
        .filter(|r| !r.hidden)
        .map(|r| r.value.clone())
        .collect();
    let mut packs = Vec::with_capacity(manifest.packs.len());
    for (&id, pack) in &manifest.packs {
        let words = manifest.words(root, id)?;
        packs.push(BundlePack {
            name: pack.name.clone(),
            enabled: pack.enabled,
            words,
        });
    }
    let total = phrases.len() + packs.len();
    let payload = Bundle {
        kind: BUNDLE_KIND.to_owned(),
        phrases,
        packs,
        settings: settings.clone(),
    };
    store::save(path, &payload)?;
    Ok(total)
}

pub(crate) struct ImportedBundle {
    pub table: udp::Table,
    pub manifest: Manifest,
    pub settings: Settings,
    pub added_phrases: usize,
    pub added_packs: usize,
}

pub(crate) fn import(
    root: &Path,
    path: &Path,
    current_table: &udp::Table,
    next_id: &mut u64,
    current_manifest: &Manifest,
    warnings: &mut Vec<String>,
) -> Result<ImportedBundle> {
    store::regular(path)?;
    let bundle: Bundle = store::parse(&store::bounded(path, BUNDLE_LIMIT)?)?;
    if bundle.kind != BUNDLE_KIND {
        return Err(invalid("不是有效的 MSPY 迁移包文件"));
    }

    let mut table = current_table.clone();
    let mut exact = HashSet::new();
    let mut positions = HashSet::new();
    for r in &table.rows {
        exact.insert((r.value.code.clone(), r.value.text.clone()));
        positions.insert((r.value.code.clone(), r.value.rank));
    }

    let now = codec::now()?;
    let mut added_phrases = 0usize;
    let mut skipped_conflicts = 0usize;
    for raw_phrase in bundle.phrases {
        let phrase = udp::normalize(raw_phrase)?;
        if exact.contains(&(phrase.code.clone(), phrase.text.clone())) {
            continue;
        }
        if positions.contains(&(phrase.code.clone(), phrase.rank)) {
            skipped_conflicts += 1;
            continue;
        }
        *next_id += 1;
        let row = udp::create(RowId(*next_id), phrase.clone(), None, now)?;
        exact.insert((phrase.code.clone(), phrase.text.clone()));
        positions.insert((phrase.code, phrase.rank));
        table.rows.push(row);
        added_phrases += 1;
    }
    if skipped_conflicts > 0 {
        warnings.push(format!(
            "迁移包中有 {skipped_conflicts} 条短语与本机已有编码位次冲突，已保留本机短语"
        ));
    }
    table.sort();

    let mut manifest = current_manifest.clone();
    let mut existing_packs: HashSet<(String, String)> = manifest
        .packs
        .iter()
        .filter_map(|(id, p)| manifest.hashes.get(id).map(|h| (p.name.clone(), h.clone())))
        .collect();
    let mut added_packs = 0usize;
    for pack in bundle.packs {
        if pack.words.is_empty() {
            continue;
        }
        for w in &pack.words {
            Key::from_word(w)?;
        }
        let mut raw_jsonl = Vec::new();
        for w in &pack.words {
            raw_jsonl.extend(store::serialize(w)?);
            raw_jsonl.push(b'\n');
        }
        let digest = store::digest(&raw_jsonl);
        let name = pack.name.trim().to_owned();
        if existing_packs.contains(&(name.clone(), digest.clone())) {
            continue;
        }
        let before_ids: HashSet<PackId> = manifest.packs.keys().copied().collect();
        manifest.install(root, &Target::NewPack(name.clone()), &pack.words)?;
        if let Some((&new_id, installed)) = manifest
            .packs
            .iter_mut()
            .find(|(id, _)| !before_ids.contains(id))
        {
            installed.enabled = pack.enabled;
            let _ = new_id;
        }
        existing_packs.insert((name, digest));
        added_packs += 1;
    }

    Ok(ImportedBundle {
        table,
        manifest,
        settings: bundle.settings,
        added_phrases,
        added_packs,
    })
}
