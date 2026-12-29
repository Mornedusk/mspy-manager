use crate::{
    codec::{self, ih, pinned, udp},
    db::{Db, Owners},
    *,
};
use std::{collections::HashSet, path::Path};

pub struct Engine {
    root: PathBuf,
    ime: Box<dyn LiveIme>,
    connection: Option<rusqlite::Connection>,
    state: Option<State>,
    preview: Option<import::Batch>,
    token: u64,
}

#[derive(Clone)]
struct State {
    view: ViewData,
    base: Image,
    image: Image,
    base_udp_table: Arc<udp::Table>,
    table: Arc<udp::Table>,
    ownership: Arc<Owners>,
    data_version: i64,
    capacity_warning: Option<String>,
}
fn get(image: &Image, s: Slot) -> Option<&Bytes> {
    image.get(&s).and_then(Option::as_ref)
}
fn bytes(image: &Image, s: Slot) -> Option<&[u8]> {
    get(image, s).map(AsRef::as_ref)
}
fn fresh(ime: &mut dyn LiveIme) -> Result<Image> {
    let image = ime.read()?;
    if Slot::ALL.iter().any(|s| !image.contains_key(s)) {
        return Err(Error::new(
            ErrorKind::Platform,
            "输入法未返回所有文件的状态",
        ));
    }
    Ok(image)
}

impl State {
    fn load(db: &Db<'_>, base: Image, warnings: &mut Vec<String>) -> Result<Self> {
        let mut view = ViewData {
            revision: 0,
            dirty: vec![],
            packs_dirty: false,
            capabilities: Default::default(),
            phrase_groups: Arc::default(),
            phrases: Arc::default(),
            packs: Arc::default(),
            candidates: Arc::default(),
            history_bytes: bytes(&base, Slot::History).map(|b| b.len() as u64),
            settings: db.settings()?,
        };
        let mut candidates = Vec::new();
        let mut table = udp::Table::default();
        for (&slot, value) in &base {
            let cap = codec::capability(slot, value.as_deref());
            if cap.readable
                && let Some(data) = value
            {
                match slot {
                    Slot::Udp => {
                        table = udp::decode(data)?;
                        let hidden = table.rows.iter().filter(|r| r.preserved()).count();
                        if hidden > 0 {
                            warnings.push(format!("已保留 {hidden} 条隐藏或特殊短语"));
                        }
                    }
                    Slot::Pinned | Slot::Deleted => {
                        candidates.extend(pinned::decode(slot, data)?.rows)
                    }
                    _ => {}
                }
            }
            view.capabilities.insert(slot, cap);
        }
        db.bootstrap(view.capabilities[&Slot::Udp].readable.then_some(&table))?;
        view.candidates = candidates.into();
        let mut state = Self {
            view,
            image: base.clone(),
            base,
            base_udp_table: Arc::new(table),
            table: Arc::default(),
            ownership: Arc::default(),
            data_version: db.version()?,
            capacity_warning: None,
        };
        state.rebuild(db, PartitionKind::Phrase, warnings)?;
        state.rebuild(db, PartitionKind::Dict, warnings)?;
        Ok(state)
    }
    fn rebuild(
        &mut self,
        db: &Db<'_>,
        kind: PartitionKind,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        let mut packs = db.list_partitions(kind)?;
        match kind {
            PartitionKind::Phrase => {
                self.view.phrase_groups = packs.into();
                self.view.phrases = db.list_all_phrases()?.into();
                if !self.view.capabilities[&Slot::Udp].writable {
                    return Ok(());
                }
                let table = merge::compile_udp(&self.base_udp_table, &self.view.phrases)?;
                let raw = table.encode(None)?;
                let image = if raw.as_ref() == get(&self.base, Slot::Udp) {
                    get(&self.base, Slot::Udp).cloned()
                } else {
                    table.encode(Some(store::millis()? / 1000))?
                };
                self.table = Arc::new(table);
                self.set(Slot::Udp, image);
                if self
                    .view
                    .phrases
                    .iter()
                    .any(|r| r.phrase.text.encode_utf16().count() > 64)
                {
                    warnings.push("包含超过 Windows 设置 64 单元限制的短语".into());
                }
            }
            PartitionKind::Dict => {
                if self.view.capabilities[&Slot::Udl].writable {
                    let plan =
                        merge::compile_udl(db, &mut packs, get(&self.base, Slot::Udl), warnings)?;
                    self.capacity_warning = plan.capacity_warning;
                    warnings.extend(self.capacity_warning.iter().cloned());
                    self.ownership = Arc::new(plan.ownership);
                    self.set(Slot::Udl, plan.bytes);
                    self.view.packs_dirty = self.view.dirty.contains(&Slot::Udl);
                }
                self.view.packs = packs.into();
            }
        }
        Ok(())
    }
    fn clean(&self) -> Result<()> {
        if self.view.packs_dirty || !self.view.dirty.is_empty() {
            return Err(Error::new(ErrorKind::Busy, "请先应用待同步的更改"));
        }
        Ok(())
    }
    fn writable(&self, s: Slot) -> Result<()> {
        let cap = self.view.capabilities.get(&s).ok_or_else(changed)?;
        if !cap.writable {
            return Err(unsupported(cap.reason.as_deref().unwrap_or("文件为只读")));
        }
        Ok(())
    }
    fn set(&mut self, s: Slot, b: Option<Bytes>) {
        self.image.insert(s, b);
        self.view.dirty = Slot::ALL
            .into_iter()
            .filter(|s| self.image.get(s) != self.base.get(s))
            .collect();
    }

    fn remove(&mut self, ids: Vec<RowId>) -> Result<()> {
        let ids: HashSet<_> = ids.into_iter().collect();
        if ids.len()
            != self
                .view
                .candidates
                .iter()
                .filter(|c| ids.contains(&c.id))
                .count()
        {
            return Err(changed());
        }
        for slot in [Slot::Pinned, Slot::Deleted] {
            let mut rows = self
                .view
                .candidates
                .iter()
                .filter(|r| r.slot == slot)
                .peekable();
            if !rows.clone().any(|r| ids.contains(&r.id)) {
                continue;
            }
            self.writable(slot)?;
            let mut data = pinned::decode(slot, bytes(&self.image, slot).ok_or_else(changed)?)?;
            for r in &mut data.rows {
                r.id = rows.next().ok_or_else(changed)?.id;
            }
            let out = data.encode(|id| !ids.contains(&id), Some(codec::now()?))?;
            self.set(slot, Some(out));
        }
        self.view.candidates = self
            .view
            .candidates
            .iter()
            .filter(|c| !ids.contains(&c.id))
            .cloned()
            .collect();
        Ok(())
    }

    fn apply(
        &mut self,
        root: &Path,
        conn: &mut rusqlite::Connection,
        ime: &mut dyn LiveIme,
        warnings: &mut Vec<String>,
    ) -> Result<Detail> {
        warnings.extend(self.capacity_warning.iter().cloned());
        if self.clean().is_ok() {
            return Ok(Detail::None);
        }
        let mut changes = Image::new();
        for &slot in &self.view.dirty {
            self.writable(slot)?;
            let b = self.image.get(&slot).ok_or_else(changed)?;
            if let Some(bytes) = b.as_deref() {
                let cap = codec::capability(slot, Some(bytes));
                if !cap.writable {
                    return Err(unsupported("写入前重新解码失败"));
                }
            }
            changes.insert(slot, b.clone());
        }

        let db = Db::begin(conn)?;
        if self.data_version != db.version()? {
            return Err(changed());
        }
        let (report, live) = commit::commit(root, db, ime, &self.base, &changes, &self.ownership)?;
        if live == self.image {
            self.base = live;
            if changes.contains_key(&Slot::Udp) {
                // Use the published header timestamp for future byte comparisons.
                self.base_udp_table = Arc::new(
                    bytes(&self.base, Slot::Udp)
                        .map(udp::decode)
                        .transpose()?
                        .unwrap_or_default(),
                );
            }
            self.view.dirty.clear();
            self.view.packs_dirty = false;
        } else {
            // Refresh even unrelated slots changed by Windows during commit.
            let db = Db::begin(conn)?;
            *self = Self::load(&db, live, warnings)?;
            db.commit()?;
        }
        Ok(Detail::Applied { report })
    }
}

impl Engine {
    pub fn new(root: PathBuf, ime: Box<dyn LiveIme>) -> Self {
        Self {
            root,
            ime,
            connection: None,
            state: None,
            preview: None,
            token: 0,
        }
    }
    pub fn execute(&mut self, revision: u64, cmd: Command) -> Result<Reply> {
        let last = self.state.as_ref().map_or(0, |s| s.view.revision);
        if last != revision {
            return Err(changed());
        }
        let mut warnings = Vec::new();
        let loading = matches!(cmd, Command::Load | Command::Discard);
        let quick = matches!(cmd, Command::QuickAdd(_));
        let apply = matches!(cmd, Command::Apply) || quick;
        let _profile = store::ProfileLock::acquire(&self.root)?;
        let live = if loading {
            if matches!(cmd, Command::Load)
                && let Some(state) = &self.state
            {
                state.clean()?;
            }
            let live = fresh(self.ime.as_mut())?;
            let mut conn = db::open(&self.root)?;
            commit::recover(&self.root, Db::begin(&mut conn)?, &live)?;
            self.connection = Some(conn);
            Some(live)
        } else {
            if self.root.join("pending.json").try_exists()? {
                return Err(commit::recovery());
            }
            None
        };
        let conn = self.connection.as_mut().ok_or_else(changed)?;
        let db = Db::begin(conn)?;
        let mut state = if let Some(live) = live {
            State::load(&db, live, &mut warnings)?
        } else {
            let state = self.state.clone().ok_or_else(changed)?;
            // Reject stale views if another process committed between commands.
            if state.data_version != db.version()? {
                return Err(changed());
            }
            state
        };
        let mut detail = Detail::None;
        let mut mutate = true;
        let mut rebuild = None;
        match cmd {
            Command::Load | Command::Discard | Command::Apply => {}
            Command::CreatePartition { kind, name } => {
                db.create_partition(kind, &name, SourceKind::Manual)?;
                rebuild = Some(kind);
            }
            Command::RenamePartition { id, name } => {
                db.rename_partition(id, &name)?;
                rebuild = Some(db.kind(id)?);
            }
            Command::MovePartition { id, up } => {
                db.move_partition(id, up)?;
                rebuild = Some(db.kind(id)?);
            }
            Command::EnablePack { id, enabled } => {
                db.set_partition_enabled(id, enabled)?;
                rebuild = Some(db.kind(id)?);
            }
            Command::UninstallPack(id) => {
                rebuild = Some(db.kind(id)?);
                db.delete_partition(id)?;
            }
            Command::PutPhrase { id, group, value } => {
                db.put_phrase(id, group, value)?;
                rebuild = Some(PartitionKind::Phrase);
            }
            Command::DeletePhrases(ids) => {
                db.delete_phrases(ids)?;
                rebuild = Some(PartitionKind::Phrase);
            }
            Command::QuickAdd(value) => {
                state.clean()?;
                state.writable(Slot::Udp)?;
                db.put_phrase(None, None, value)?;
                rebuild = Some(PartitionKind::Phrase);
            }
            Command::PutWord {
                pack,
                id,
                text,
                code,
                weight,
            } => {
                let (word, ambiguous) = annotate::annotate(&text, code.as_deref(), weight)?;
                if ambiguous {
                    warnings.push("已自动注音，请核对多音字读音".into());
                }
                db.put_word(pack, id, word)?;
                rebuild = Some(PartitionKind::Dict);
            }
            Command::DeleteWords { pack, ids } => {
                db.delete_words(pack, ids)?;
                rebuild = Some(PartitionKind::Dict);
            }
            Command::BrowsePack(pack) => {
                detail = Detail::Words {
                    pack,
                    rows: db.list_dict_words(pack)?.into(),
                };
                mutate = false;
            }
            Command::PreviewImport(req) => {
                let kind = match &req.target {
                    Target::Phrases | Target::NewPhraseGroup(_) => PartitionKind::Phrase,
                    Target::NewPack(_) => PartitionKind::Dict,
                    Target::UpdatePack(id) => db.kind(*id)?,
                };
                self.token = self.token.checked_add(1).ok_or_else(changed)?;
                let batch = import::parse(req, self.token, kind)?;
                detail = Detail::Preview(batch.preview.clone());
                self.preview = Some(batch);
                mutate = false;
            }
            Command::CancelImport(token) => {
                if self
                    .preview
                    .as_ref()
                    .is_none_or(|b| b.preview.token != token)
                {
                    return Err(changed());
                }
                self.preview = None;
                mutate = false;
            }
            Command::AcceptImport {
                token,
                policy,
                allow_ambiguous,
            } => {
                let batch = self
                    .preview
                    .as_ref()
                    .filter(|b| b.preview.token == token)
                    .ok_or_else(changed)?;

                batch.accept(&db, policy, allow_ambiguous, &mut warnings)?;
                rebuild = Some(batch.kind);
            }
            Command::ExportPhrases {
                path,
                format,
                selection,
            } => {
                if !state
                    .view
                    .capabilities
                    .get(&Slot::Udp)
                    .is_some_and(|c| c.readable)
                {
                    return Err(unsupported("无法读取短语文件"));
                }
                let selected;
                let table = if let Some(ids) = &selection {
                    // Explicit selection can include disabled groups or rows
                    // deduplicated out of the native view.
                    let keep: HashSet<_> = ids.iter().copied().collect();
                    let mut table = udp::Table::default();
                    table.inherit_header(&state.base_udp_table);
                    let now = codec::now()?;
                    for row in state.view.phrases.iter().filter(|r| keep.contains(&r.id)) {
                        table
                            .rows
                            .push(udp::create(row.id, row.phrase.clone(), None, now)?);
                    }
                    table.sort();
                    selected = table;
                    &selected
                } else {
                    state.table.as_ref()
                };
                detail = Detail::Exported(import::export(
                    &self.root,
                    &path,
                    format,
                    table,
                    selection,
                    &mut warnings,
                )?);
                mutate = false;
            }
            Command::ExportUdl { path, format } => {
                if !state
                    .view
                    .capabilities
                    .get(&Slot::Udl)
                    .is_some_and(|c| c.readable)
                {
                    return Err(unsupported("无法读取词库文件"));
                }
                detail = Detail::Exported(import::export_udl(
                    &self.root,
                    &path,
                    format,
                    bytes(&state.image, Slot::Udl),
                    &mut warnings,
                )?);
                mutate = false;
            }

            Command::ExportBundle { path } => {
                detail = Detail::Exported(bundle::export(&self.root, &path, &db)?);
                mutate = false;
            }
            Command::ImportBundle { path } => {
                detail = bundle::import(&path, &db, &mut warnings)?;
                state.view.settings = db.settings()?;
                state.rebuild(&db, PartitionKind::Phrase, &mut warnings)?;
                rebuild = Some(PartitionKind::Dict);
            }
            Command::RemoveCandidates(ids) => state.remove(ids)?,
            Command::Pin(c) | Command::Block(c) => {
                if c.id.0 != 0 && !state.view.candidates.contains(&c) {
                    return Err(changed());
                }
                return Err(unsupported(
                    "无法从文本推导原生候选标识符，仅可取消已有固定或屏蔽",
                ));
            }
            Command::ClearHistory => {
                state.writable(Slot::History)?;
                let b = ih::clear(bytes(&state.image, Slot::History).ok_or_else(changed)?)?;
                state.view.history_bytes = Some(b.len() as u64);
                state.set(Slot::History, Some(b));
            }

            Command::SaveSettings(s) => {
                db.save_settings(&s)?;
                state.view.settings = s;
            }
        }
        if let Some(kind) = rebuild {
            state.rebuild(&db, kind, &mut warnings)?;
        }
        db.commit()?;
        if quick {
            // The local edit is durable even if the IME rejects the write.
            // Retain the current revision on failure so Apply can retry.
            self.state = Some(state.clone());
            self.preview = None;
        }
        if apply {
            detail = state.apply(&self.root, conn, self.ime.as_mut(), &mut warnings)?;
        }
        if mutate {
            state.view.revision = last.checked_add(1).ok_or_else(changed)?;
            self.preview = None;
        }
        let view = Arc::new(state.view.clone());
        self.state = Some(state);
        Ok(Reply {
            view,
            detail,
            warnings,
        })
    }
}
