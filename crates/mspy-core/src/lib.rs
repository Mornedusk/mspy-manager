#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorKind {
    Io,
    BadFormat,
    Unsupported,
    Invalid,
    Conflict,
    Changed,
    Busy,
    Denied,
    RecoveryRequired,
    Platform,
}

#[derive(Clone, Debug)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
    pub os_code: Option<u32>,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            os_code: None,
        }
    }

    pub fn with_os_code(kind: ErrorKind, message: impl Into<String>, os_code: u32) -> Self {
        Self {
            kind,
            message: message.into(),
            os_code: Some(os_code),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.os_code {
            Some(code) => write!(f, "{:?}: {} (os error {})", self.kind, self.message, code),
            None => write!(f, "{:?}: {}", self.kind, self.message),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        let kind = match err.kind() {
            std::io::ErrorKind::PermissionDenied => ErrorKind::Denied,
            _ => ErrorKind::Io,
        };
        let os_code = err.raw_os_error().and_then(|c| u32::try_from(c).ok());
        Self {
            kind,
            message: err.to_string(),
            os_code,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Slot {
    Udp,
    Udl,
    Pinned,
    Deleted,
    History,
}

impl Slot {
    pub const ALL: [Slot; 5] = [
        Slot::Udp,
        Slot::Udl,
        Slot::Pinned,
        Slot::Deleted,
        Slot::History,
    ];
}

pub type Bytes = Arc<[u8]>;
pub type Image = BTreeMap<Slot, Option<Bytes>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reload {
    Observed,
    Pending,
    Unavailable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommitReport {
    pub reload: Reload,
    pub warning: Option<String>,
}

pub trait LiveIme: Send + 'static {
    fn read(&mut self) -> Result<Image>;
    fn commit(&mut self, expected: &Image, changes: &Image) -> Result<CommitReport>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RowId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PackId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SnapshotId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phrase {
    pub code: String,
    pub text: String,
    pub rank: u16,
}

#[derive(Clone, Debug)]
pub struct PhraseRow {
    pub id: RowId,
    pub phrase: Phrase,
    pub conflict: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub syllables: Vec<String>,
    pub weight: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: RowId,
    pub slot: Slot,
    pub text: String,
    pub code: Option<String>,
    pub rank: Option<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pack {
    pub id: PackId,
    pub name: String,
    pub enabled: bool,
    pub revision: u64,
    pub words: usize,
    pub contributed: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: SnapshotId,
    pub unix_ms: u64,
    pub label: String,
    pub slots: Vec<Slot>,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub theme: Theme,
    pub backdrop: bool,
    pub tray: bool,
    pub quick_add_hotkey: bool,
    pub keep_snapshots: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            backdrop: true,
            tray: false,
            quick_add_hotkey: true,
            keep_snapshots: 20,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Capability {
    pub readable: bool,
    pub writable: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ViewData {
    pub revision: u64,
    pub dirty: Vec<Slot>,
    pub packs_dirty: bool,
    pub capabilities: BTreeMap<Slot, Capability>,
    pub phrases: Arc<[PhraseRow]>,
    pub packs: Arc<[Pack]>,
    pub candidates: Arc<[Candidate]>,
    pub snapshots: Arc<[Snapshot]>,
    pub history_bytes: Option<u64>,
    pub settings: Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Auto,
    MsDat,
    Scel,
    Rime,
    Text,
    SogouText,
}

#[derive(Clone, Debug)]
pub enum Target {
    Phrases,
    NewPack(String),
    UpdatePack(PackId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictPolicy {
    Reject,
    KeepExisting,
    Replace,
}

#[derive(Clone, Debug)]
pub struct ImportRequest {
    pub path: PathBuf,
    pub format: Format,
    pub target: Target,
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub token: u64,
    pub accepted: usize,
    pub duplicates: usize,
    pub conflicts: usize,
    pub rejected: usize,
    pub ambiguous: usize,
    pub sample: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Command {
    Load,
    Discard,
    PutPhrase {
        id: Option<RowId>,
        value: Phrase,
    },
    DeletePhrases(Vec<RowId>),
    QuickAdd(Phrase),
    PreviewImport(ImportRequest),
    AcceptImport {
        token: u64,
        policy: ConflictPolicy,
        allow_ambiguous: bool,
    },
    CancelImport(u64),
    ExportPhrases {
        path: PathBuf,
        format: Format,
        selection: Option<Vec<RowId>>,
    },
    EnablePack {
        id: PackId,
        enabled: bool,
    },
    UninstallPack(PackId),
    BrowsePack(PackId),
    RemoveCandidates(Vec<RowId>),
    Pin(Candidate),
    Block(Candidate),
    ClearHistory,
    SaveSettings(Settings),
    TakeSnapshot(String),
    Restore(SnapshotId),
    Apply,
}

#[derive(Clone, Debug)]
pub enum Detail {
    None,
    Preview(Preview),
    Words {
        pack: PackId,
        rows: Arc<[Word]>,
    },
    Exported(usize),
    Saved(SnapshotId),
    Applied {
        backup: SnapshotId,
        report: CommitReport,
    },
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub view: Arc<ViewData>,
    pub detail: Detail,
    pub warnings: Vec<String>,
}

pub struct Engine {
    _root: PathBuf,
    _ime: Box<dyn LiveIme>,
}

impl Engine {
    pub fn new(root: PathBuf, ime: Box<dyn LiveIme>) -> Self {
        Self {
            _root: root,
            _ime: ime,
        }
    }

    pub fn execute(&mut self, _revision: u64, _cmd: Command) -> Result<Reply> {
        Err(Error::new(
            ErrorKind::Unsupported,
            "mspy-core engine not yet implemented",
        ))
    }
}

pub fn filter_phrases(rows: &[PhraseRow], query: &str) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return (0..rows.len()).collect();
    }
    rows.iter()
        .enumerate()
        .filter_map(|(idx, row)| {
            if row.phrase.code.to_ascii_lowercase().contains(&q)
                || row.phrase.text.to_lowercase().contains(&q)
            {
                Some(idx)
            } else {
                None
            }
        })
        .collect()
}

pub fn filter_words(rows: &[Word], query: &str) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return (0..rows.len()).collect();
    }
    rows.iter()
        .enumerate()
        .filter_map(|(idx, row)| {
            let joined = row.syllables.join(" ");
            let compact = row.syllables.concat();
            if row.text.to_lowercase().contains(&q)
                || joined.to_ascii_lowercase().contains(&q)
                || compact.to_ascii_lowercase().contains(&q)
            {
                Some(idx)
            } else {
                None
            }
        })
        .collect()
}

const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<Engine>();
    assert_send::<Command>();
    assert_send::<Reply>();
};
