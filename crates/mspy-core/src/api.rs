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
pub enum PartitionKind {
    Phrase,
    Dict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SourceKind {
    Manual,
    System,
    Sogou,
    Rime,
    MsDat,
    Text,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "自建",
            Self::System => "系统原有",
            Self::Sogou => "搜狗",
            Self::Rime => "Rime",
            Self::MsDat => "微软 .dat",
            Self::Text => "纯文本",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phrase {
    pub code: String,
    pub text: String,
    pub rank: u16,
}

#[derive(Clone, Debug)]
pub struct PhraseRow {
    pub id: RowId,
    pub group_id: PackId,
    pub group_name: String,
    pub group_source: SourceKind,
    pub enabled: bool,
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
pub struct WordRow {
    pub id: RowId,
    pub word: Word,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: RowId,
    pub slot: Slot,
    pub text: String,
    pub code: Option<String>,
    pub rank: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    pub id: PackId,
    pub kind: PartitionKind,
    pub name: String,
    pub source: SourceKind,
    pub builtin: bool,
    pub enabled: bool,
    pub priority: i32,
    pub revision: u64,
    pub words: usize,
    pub contributed: usize,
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            backdrop: true,
            tray: false,
            quick_add_hotkey: true,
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
    pub phrase_groups: Arc<[Pack]>,
    pub phrases: Arc<[PhraseRow]>,
    pub packs: Arc<[Pack]>,
    pub candidates: Arc<[Candidate]>,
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
    NewPhraseGroup(String),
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
    CreatePartition {
        kind: PartitionKind,
        name: String,
    },
    RenamePartition {
        id: PackId,
        name: String,
    },
    MovePartition {
        id: PackId,
        up: bool,
    },
    PutPhrase {
        id: Option<RowId>,
        group: Option<PackId>,
        value: Phrase,
    },
    DeletePhrases(Vec<RowId>),
    QuickAdd(Phrase),
    PutWord {
        pack: PackId,
        id: Option<RowId>,
        text: String,
        code: Option<String>,
        weight: Option<u32>,
    },
    DeleteWords {
        pack: PackId,
        ids: Vec<RowId>,
    },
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
    ExportUdl {
        path: PathBuf,
        format: Format,
    },
    ExportBundle {
        path: PathBuf,
    },
    ImportBundle {
        path: PathBuf,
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
    Apply,
}

#[derive(Clone, Debug)]
pub enum Detail {
    None,
    Preview(Preview),
    Words { pack: PackId, rows: Arc<[WordRow]> },
    Exported(usize),
    BundleImported { phrases: usize, packs: usize },
    Applied { report: CommitReport },
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub view: Arc<ViewData>,
    pub detail: Detail,
    pub warnings: Vec<String>,
}
