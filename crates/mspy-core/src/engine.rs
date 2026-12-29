use crate::{
    codec::{self, ih, pinned, udp},
    packs::Manifest,
    *,
};
use std::{collections::HashSet, path::Path};

pub struct Engine {
    root: PathBuf,
    ime: Box<dyn LiveIme>,
    state: Option<State>,
    preview: Option<import::Batch>,
    token: u64,
}

// A command works on a cheap clone. Publish it only on success, including
// QuickAdd, so failed validation or a failed commit cannot leave a draft.
#[derive(Clone)]
struct State {
    view: ViewData,
    base: Image,
    image: Image,
    disk: Arc<Manifest>,
    staged: Arc<Manifest>,
    table: Arc<udp::Table>,
    next: u64,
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
    fn load(root: &Path, ime: &mut dyn LiveIme, warnings: &mut Vec<String>) -> Result<Self> {
        let base = fresh(ime)?;
        snapshot::recover(root, &base)?;
        let disk = Arc::new(Manifest::load(root)?);
        let view = ViewData {
            revision: 0,
            dirty: vec![],
            packs_dirty: false,
            capabilities: Default::default(),
            phrases: Arc::default(),
            packs: disk.list(),
            candidates: Arc::default(),
            snapshots: snapshot::list(root, None, None, warnings)?,
            history_bytes: None,
            settings: store::load(&root.join("settings.json"))?,
        };
        let mut state = Self {
            view,
            image: Image::new(),
            base: Image::new(),
            staged: disk.clone(),
            disk,
            next: 0,
            table: Arc::default(),
        };
        state.refresh_live(base, warnings);
        Ok(state)
    }
    // After a commit only external edits differ from the staged image. Keep
    // existing row IDs elsewhere and isolate unreadable slots as on load.
    fn refresh_live(&mut self, live: Image, warnings: &mut Vec<String>) {
        for (&slot, value) in &live {
            if self.image.get(&slot) == Some(value) {
                continue;
            }
            let b = value.as_deref();
            let mut cap = codec::capability(slot, b);
            let result = if slot == Slot::Udl && cap.readable {
                merge::refresh(Arc::make_mut(&mut self.staged), b).map(|count| {
                    if count > 0 {
                        warnings.push(format!("已保护 {count} 个有学习或删除记录的词条"));
                    }
                    self.view.packs = self.staged.list();
                })
            } else {
                let show = cap.readable || slot == Slot::History;
                self.update_rows(slot, if show { b } else { None })
            };
            if let Err(e) = result {
                cap = Capability {
                    readable: false,
                    writable: false,
                    reason: Some(e.message),
                };
            }
            if slot == Slot::Udp && cap.readable {
                let hidden = self.table.rows.iter().filter(|r| r.hidden).count();
                if hidden > 0 {
                    warnings.push(format!("已保留 {hidden} 条隐藏短语"));
                }
                if self
                    .table
                    .rows
                    .iter()
                    .any(|r| r.value.text.encode_utf16().count() > 64)
                {
                    warnings.push("包含超过 Windows 设置 64 单元限制的短语".into());
                }
            }
            self.view.capabilities.insert(slot, cap);
        }
        self.base = live;
        self.image = self.base.clone();
    }
    fn clean(&self) -> Result<()> {
        if self.view.packs_dirty || !self.view.dirty.is_empty() {
            return Err(Error::new(ErrorKind::Busy, "请先应用或放弃暂存更改"));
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
    fn phrases(&mut self, table: udp::Table) -> Result<()> {
        self.writable(Slot::Udp)?;
        if table.rows == self.table.rows {
            return Ok(());
        }
        let image = table.encode(Some(store::millis()? / 1000))?;
        self.set(Slot::Udp, image);
        self.view.phrases = table.view();
        self.table = Arc::new(table);
        Ok(())
    }
    fn put(&mut self, id: Option<RowId>, value: Phrase, warnings: &mut Vec<String>) -> Result<()> {
        self.writable(Slot::Udp)?;
        let value = udp::normalize(value)?;
        if value.text.encode_utf16().count() > 64 {
            warnings.push("短语超过 Windows 设置的 64 单元限制".into())
        }
        let mut table = self.table.as_ref().clone();
        if let Some(id) = id
            && !table.rows.iter().any(|r| r.id == id && !r.hidden)
        {
            return Err(changed());
        }
        for row in &table.rows {
            if Some(row.id) == id || row.value.code != value.code {
                continue;
            }
            if row.value.rank == value.rank || (row.first.is_none() && row.value.text == value.text)
            {
                return Err(Error::new(
                    ErrorKind::Conflict,
                    "短语重复或该编码的候选位置已被占用",
                ));
            }
        }
        let now = codec::now()?;
        if let Some(id) = id {
            let row = table
                .rows
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(changed)?;
            if row.value == value {
                return Ok(());
            }
            *row = udp::create(id, value, Some(row), now)?;
        } else {
            self.next += 1;
            table
                .rows
                .push(udp::create(RowId(self.next), value, None, now)?);
        }
        table.sort();
        self.phrases(table)
    }
    fn packs(&mut self, root: &Path, mut desired: Manifest) -> Result<()> {
        self.writable(Slot::Udl)?;
        let new = merge::plan(root, &self.disk, &mut desired, get(&self.base, Slot::Udl))?;
        self.set(Slot::Udl, new);
        self.view.packs_dirty =
            desired.packs != self.disk.packs || desired.hashes != self.disk.hashes;
        self.view.packs = desired.list();
        self.staged = Arc::new(desired);
        Ok(())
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
    fn update_rows(&mut self, slot: Slot, b: Option<&[u8]>) -> Result<()> {
        match slot {
            Slot::Udp => {
                let table = b.map(udp::decode).transpose()?.unwrap_or_default();
                self.next = table.rows.len() as u64;
                self.view.phrases = table.view();
                self.table = Arc::new(table);
            }
            Slot::Pinned | Slot::Deleted => {
                let mut rows: Vec<_> = self
                    .view
                    .candidates
                    .iter()
                    .filter(|r| r.slot != slot)
                    .cloned()
                    .collect();
                if let Some(bytes) = b {
                    rows.extend(pinned::decode(slot, bytes)?.rows);
                }
                rows.sort_by_key(|r| r.slot);
                self.view.candidates = rows.into();
            }
            Slot::History => self.view.history_bytes = b.map(|a| a.len() as u64),
            Slot::Udl => {}
        }
        Ok(())
    }
    fn restore(&mut self, root: &Path, id: SnapshotId) -> Result<()> {
        self.clean()?;
        let (image, manifest) = snapshot::restore(root, id)?;
        if let Some(mut m) = manifest {
            merge::refresh(&mut m, bytes(&image, Slot::Udl))?;
            self.view.packs_dirty =
                m.packs != self.disk.packs || m.ownership != self.disk.ownership;
            self.view.packs = m.list();
            self.staged = Arc::new(m);
        }
        for (slot, b) in image {
            if self.base.get(&slot) == Some(&b) {
                continue;
            }
            self.writable(slot)?;
            self.update_rows(slot, b.as_deref())?;
            self.set(slot, b);
        }
        Ok(())
    }
    fn apply(
        &mut self,
        root: &Path,
        ime: &mut dyn LiveIme,
        label: &str,
        warnings: &mut Vec<String>,
    ) -> Result<Detail> {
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
        let mut staged = self.staged.as_ref().clone();
        staged.generation = self.disk.generation.checked_add(1).ok_or_else(changed)?;
        let (backup, report, live) =
            snapshot::commit(root, ime, &self.base, &changes, &self.disk, &staged, label)?;
        self.staged = Arc::new(staged);
        self.disk = self.staged.clone();
        self.refresh_live(live, warnings);
        self.view.dirty.clear();
        self.view.packs_dirty = false;
        self.view.snapshots = snapshot::list(
            root,
            Some(self.view.settings.keep_snapshots),
            Some(backup.id),
            warnings,
        )
        .unwrap_or_else(|_| {
            warnings.push("已保存，但无法完成快照清理".into());
            std::iter::once(backup.clone())
                .chain(self.view.snapshots.iter().cloned())
                .collect()
        });
        Ok(Detail::Applied {
            backup: backup.id,
            report,
        })
    }
}

impl Engine {
    pub fn new(root: PathBuf, ime: Box<dyn LiveIme>) -> Self {
        Self {
            root,
            ime,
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
        // Acquire before inspecting pending.json. Keep a single lease through
        // recovery, pack allocation, or the entire save including pruning.
        let writes_profile = loading
            || matches!(
                cmd,
                Command::QuickAdd(_)
                    | Command::Apply
                    | Command::Restore(_)
                    | Command::SaveSettings(_)
                    | Command::TakeSnapshot(_)
                    | Command::AcceptImport { .. }
            );
        let _profile = writes_profile
            .then(|| store::ProfileLock::acquire(&self.root))
            .transpose()?;
        let mut state = if loading {
            if matches!(cmd, Command::Load)
                && let Some(s) = &self.state
            {
                s.clean()?;
            }
            State::load(&self.root, self.ime.as_mut(), &mut warnings)?
        } else {
            let s = self.state.clone().ok_or_else(changed)?;
            if self.root.join("pending.json").try_exists()? {
                return Err(snapshot::recovery());
            }
            s
        };
        let mut detail = Detail::None;
        let mut mutate = true;
        match cmd {
            Command::Load | Command::Discard => {}
            Command::PutPhrase { id, value } => state.put(id, value, &mut warnings)?,
            Command::DeletePhrases(ids) => {
                state.writable(Slot::Udp)?;
                let mut ids: HashSet<_> = ids.into_iter().collect();
                let mut table = state.table.as_ref().clone();
                table.rows.retain(|r| r.hidden || !ids.remove(&r.id));
                if !ids.is_empty() {
                    return Err(changed());
                }
                state.phrases(table)?;
            }
            Command::QuickAdd(value) => {
                state.clean()?;
                state.put(None, value, &mut warnings)?;
                detail = state.apply(&self.root, self.ime.as_mut(), "快速添加前", &mut warnings)?;
            }
            Command::PreviewImport(req) => {
                match &req.target {
                    Target::Phrases => state.writable(Slot::Udp)?,
                    Target::UpdatePack(id) if !state.staged.packs.contains_key(id) => {
                        return Err(changed());
                    }
                    _ => state.writable(Slot::Udl)?,
                }
                self.token = self.token.checked_add(1).ok_or_else(changed)?;
                let batch = import::parse(req, self.token, &state.table)?;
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
                if matches!(batch.target, Target::Phrases) {
                    let table = batch.accept(&state.table, policy, &mut state.next)?;
                    state.phrases(table)?;
                } else {
                    let words: Vec<_> = batch
                        .words
                        .iter()
                        .filter(|(_, a)| !*a || allow_ambiguous)
                        .map(|(w, _)| w.clone())
                        .collect();
                    if words.len() < batch.words.len() {
                        warnings.push(format!(
                            "已跳过 {} 个多音词",
                            batch.words.len() - words.len()
                        ))
                    }
                    let mut desired = state.staged.as_ref().clone();
                    desired.install(&self.root, &batch.target, &words)?;
                    state.packs(&self.root, desired)?;
                }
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
                detail = Detail::Exported(import::export(
                    &self.root,
                    &path,
                    format,
                    &state.table,
                    selection,
                    &mut warnings,
                )?);
                mutate = false;
            }
            Command::EnablePack { id, enabled } => {
                let mut m = state.staged.as_ref().clone();
                m.packs.get_mut(&id).ok_or_else(changed)?.enabled = enabled;
                state.packs(&self.root, m)?;
            }
            Command::UninstallPack(id) => {
                let mut m = state.staged.as_ref().clone();
                m.packs.remove(&id).ok_or_else(changed)?;
                m.hashes.remove(&id);
                state.packs(&self.root, m)?;
            }
            Command::BrowsePack(pack) => {
                detail = Detail::Words {
                    pack,
                    rows: state.staged.words(&self.root, pack)?.into(),
                };
                mutate = false;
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
                if s.keep_snapshots == 0 {
                    return Err(invalid("需至少保留一个自动快照"));
                }
                let path = self.root.join("settings.json");
                if store::load::<Settings>(&path)? != state.view.settings {
                    return Err(changed());
                }
                store::save(&path, &s)?;
                state.view.settings = s;
            }
            Command::TakeSnapshot(label) => {
                if fresh(self.ime.as_mut())? != state.base
                    || Manifest::load(&self.root)? != *state.disk
                {
                    return Err(changed());
                }
                let image = state
                    .base
                    .iter()
                    .filter(|(slot, _)| {
                        state
                            .view
                            .capabilities
                            .get(slot)
                            .is_some_and(|c| c.readable)
                    })
                    .map(|(s, b)| (*s, b.clone()))
                    .collect();
                let info = snapshot::capture(&self.root, label, false, &image, &state.disk)?;
                detail = Detail::Saved(info.id);
                state.view.snapshots = std::iter::once(info)
                    .chain(state.view.snapshots.iter().cloned())
                    .collect();
            }
            Command::Restore(id) => {
                state.restore(&self.root, id)?;
                detail = state.apply(&self.root, self.ime.as_mut(), "恢复前", &mut warnings)?;
            }
            Command::Apply => {
                detail = state.apply(&self.root, self.ime.as_mut(), "应用前", &mut warnings)?
            }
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
