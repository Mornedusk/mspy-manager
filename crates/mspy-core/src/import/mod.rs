use crate::{
    codec::{self, bad, check, udl, udp},
    *,
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

mod dat;
mod rime;
mod scel;
mod txt;

const FILE_LIMIT: u64 = 128 * 1024 * 1024;
const LINE_LIMIT: usize = 1024 * 1024;

pub(crate) struct Batch {
    pub target: Target,
    pub kind: PartitionKind,
    pub source: SourceKind,
    pub preview: Preview,
    pub phrases: udp::Table,
    pub words: Vec<(Word, bool)>,
    seen: HashSet<udl::Key>,
    entries: usize,
    time: u32,
}

impl Batch {
    fn is_pack(&self) -> bool {
        self.kind == PartitionKind::Dict
    }
    fn count(&mut self) -> Result<()> {
        self.entries += 1;
        if self.entries > codec::LIMIT {
            return Err(invalid("超过 100 万条导入上限"));
        }
        Ok(())
    }
    fn warn(&mut self, s: &str) {
        if self.preview.warnings.len() < 50 && !self.preview.warnings.iter().any(|w| w == s) {
            self.preview.warnings.push(s.to_owned());
        }
    }
    fn reject(&mut self, e: Error) {
        self.preview.rejected += 1;
        self.warn(&e.message)
    }
    fn sample(&mut self, text: &str) {
        if self.preview.sample.len() < 32 {
            self.preview.sample.push(text.chars().take(256).collect())
        }
    }
    fn word(&mut self, text: &str, code: Option<&str>, weight: Option<u32>) {
        match annotate::annotate(text, code, weight)
            .and_then(|(w, a)| Ok((udl::Key::from_word(&w)?, w, a)))
        {
            Ok((key, w, a)) => {
                if !self.seen.insert(key) {
                    self.preview.duplicates += 1;
                    return;
                }
                if a {
                    self.preview.ambiguous += 1;
                }
                self.sample(&format!("{}\t{}", w.text, w.syllables.join(" ")));
                self.words.push((w, a));
                self.preview.accepted += 1;
            }
            Err(e) => self.reject(e),
        }
    }
    fn phrase(&mut self, code: &str, text: &str, rank: u16) {
        let p = Phrase {
            code: code.to_owned(),
            text: text.to_owned(),
            rank,
        };
        match udp::create(RowId(0), p, None, self.time) {
            Ok(row) => self.phrases.rows.push(row),
            Err(e) => self.reject(e),
        }
    }
    fn conflicts(&mut self) {
        // Conflicts against other groups are valid and remain visible in the
        // library. Import policy resolves collisions within this batch only.
        let mut exact = HashSet::new();
        let mut positions = HashSet::new();
        for r in std::mem::take(&mut self.phrases.rows) {
            if r.preserved() {
                self.reject(invalid("已跳过隐藏、双拼或不支持的原生记录"));
                continue;
            }
            let p = &r.value;
            if !exact.insert((p.code.clone(), p.text.clone())) {
                self.preview.duplicates += 1;
                continue;
            }
            if !positions.insert((p.code.clone(), p.rank)) {
                self.preview.conflicts += 1;
            }
            self.sample(&format!("{},{}={}", p.code, p.rank, p.text));
            if p.text.encode_utf16().count() > 64 {
                self.warn("短语超过 Windows 设置的 64 单元限制");
            }
            self.phrases.rows.push(r);
        }
        self.preview.accepted = self.phrases.rows.len();
    }
    pub fn accept(
        &self,
        db: &db::Db<'_>,
        policy: ConflictPolicy,
        allow_ambiguous: bool,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        if policy == ConflictPolicy::Reject && self.preview.conflicts != 0 {
            return Err(Error::new(
                ErrorKind::Conflict,
                "存在编码位置冲突，请选择处理方式",
            ));
        }
        let (id, replace) = match &self.target {
            Target::NewPack(name) | Target::NewPhraseGroup(name) => {
                (db.create_partition(self.kind, name, self.source)?, false)
            }
            Target::UpdatePack(id) => (*id, true),
            Target::Phrases => return Err(invalid("导入目标错误")),
        };
        if self.is_pack() {
            let words: Vec<_> = self
                .words
                .iter()
                .filter(|(_, a)| !*a || allow_ambiguous)
                .map(|(w, _)| w.clone())
                .collect();
            if words.is_empty() {
                return Err(invalid("没有可导入的词条"));
            }
            if words.len() != self.words.len() {
                warnings.push(format!(
                    "已跳过 {} 个多音词",
                    self.words.len() - words.len()
                ));
            }
            if replace {
                db.replace_partition_words(id, &words)
            } else {
                db.insert_words(id, &words)
            }
        } else {
            let mut phrases = Vec::new();
            let mut positions = HashMap::new();
            for r in &self.phrases.rows {
                let p = &r.value;
                let key = (&p.code, p.rank);
                if let Some(&i) = positions.get(&key) {
                    if policy == ConflictPolicy::Replace {
                        phrases[i] = p.clone();
                    }
                } else {
                    positions.insert(key, phrases.len());
                    phrases.push(p.clone());
                }
            }
            if phrases.is_empty() {
                return Err(invalid("没有可导入的短语"));
            }
            if replace {
                db.replace_partition_phrases(id, &phrases)
            } else {
                db.insert_phrases(id, &phrases)
            }
        }
    }
}

pub(crate) fn parse(req: ImportRequest, token: u64, kind: PartitionKind) -> Result<Batch> {
    let b = store::bounded(&req.path, FILE_LIMIT)?;
    let mut batch = Batch {
        target: match req.target {
            Target::Phrases => Target::NewPhraseGroup(
                req.path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("导入短语")
                    .to_owned(),
            ),
            other => other,
        },
        kind,
        source: SourceKind::Text,
        preview: Preview {
            token,
            accepted: 0,
            duplicates: 0,
            conflicts: 0,
            rejected: 0,
            ambiguous: 0,
            sample: vec![],
            warnings: vec![],
        },
        words: vec![],
        seen: HashSet::new(),
        entries: 0,
        time: codec::now()?,
        phrases: udp::Table::default(),
    };
    let ext = req
        .path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let format = match req.format {
        Format::Auto if dat::detect(&b) => Format::MsDat,
        Format::Auto if b.starts_with(&scel::MAGIC) || ext == "scel" => Format::Scel,
        Format::Auto if matches!(ext.as_str(), "yaml" | "tsv") => Format::Rime,
        f => f,
    };
    batch.source = match format {
        Format::MsDat => SourceKind::MsDat,
        Format::Scel | Format::SogouText => SourceKind::Sogou,
        Format::Rime => SourceKind::Rime,
        Format::Auto | Format::Text => SourceKind::Text,
    };
    match format {
        Format::MsDat => dat::parse(&b, &mut batch)?,
        Format::Scel => scel::parse(&b, &mut batch)?,
        _ => txt::parse(&b, format, &mut batch)?,
    }
    if !batch.is_pack() {
        batch.conflicts();
    }
    if batch.preview.ambiguous > 0 {
        batch.warn("多音词仅在明确同意后使用首选读音")
    }
    batch.seen = HashSet::new();
    Ok(batch)
}

pub(crate) fn export(
    root: &Path,
    path: &Path,
    fmt: Format,
    table: &udp::Table,
    selection: Option<Vec<RowId>>,
    warnings: &mut Vec<String>,
) -> Result<usize> {
    store::external(root, path)?;
    let mut selected = table.clone();
    if let Some(ids) = selection {
        let mut keep: HashSet<_> = ids.into_iter().collect();
        selected.rows.retain(|r| !r.hidden && keep.remove(&r.id));
        if !keep.is_empty() {
            return Err(changed());
        }
    }
    let bytes = match fmt {
        Format::MsDat => {
            let bytes = selected
                .encode(Some(store::millis()? / 1000))?
                .ok_or_else(|| invalid("原生文件必须至少有一条短语"))?;
            udp::decode(&bytes)?;
            bytes
        }
        Format::Text | Format::Rime | Format::SogouText => {
            if selected.rows.iter().any(|r| r.hidden) {
                warnings.push("文本导出已略过隐藏记录".into())
            }
            selected.rows.retain(|r| !r.hidden);
            if fmt == Format::Text {
                warnings.push("纯文本不保留候选位置".into())
            }
            if fmt == Format::Rime {
                warnings.push("Rime 客户端可能按权重重新排序".into())
            }
            let mut text = String::new();
            for r in &selected.rows {
                let p = &r.value;
                if r.first.is_some()
                    || p.text.contains(['\r', '\n'])
                    || udp::normalize(p.clone())? != *p
                    || (fmt == Format::Rime
                        && (p.text.contains('\t') || p.text.trim_start().starts_with('#')))
                {
                    return Err(invalid("所选格式无法无损表示该短语"));
                }
                text.push_str(&match fmt {
                    Format::Text => format!("{}={}\n", p.code, p.text),
                    Format::SogouText => format!("{},{}={}\n", p.code, p.rank, p.text),
                    _ => format!("{}\t{}\t{}\n", p.text, p.code, p.rank),
                });
            }
            text.into_bytes().into()
        }
        _ => return Err(unsupported("请选择明确的短语导出格式")),
    };
    store::atomic(path, &bytes)?;
    Ok(selected.rows.len())
}

pub(crate) fn export_udl(
    root: &Path,
    path: &Path,
    fmt: Format,
    data: Option<&[u8]>,
    warnings: &mut Vec<String>,
) -> Result<usize> {
    store::external(root, path)?;
    let table = data.map(udl::decode).transpose()?.unwrap_or_default();
    let active = table.rows.iter().filter(|r| r.active);
    match fmt {
        Format::MsDat => {
            // Keep the validated native bytes, including learning data and inactive rows.
            match data {
                Some(raw) => store::atomic(path, raw)?,
                None => store::atomic(path, &table.encode(Some(codec::now()?))?)?,
            }
            Ok(active.count())
        }
        Format::Text | Format::Rime => {
            if fmt == Format::Text {
                warnings.push("纯文本不保留读音".into());
            }
            let mut text = String::new();
            let mut count = 0;
            for row in active {
                text.push_str(&row.key.text);
                if fmt == Format::Rime {
                    text.push('\t');
                    text.push_str(&row.key.word()?.syllables.join(" "));
                }
                text.push('\n');
                count += 1;
            }
            store::atomic(path, text.as_bytes())?;
            Ok(count)
        }
        _ => Err(unsupported("请选择明确的词库导出格式")),
    }
}
