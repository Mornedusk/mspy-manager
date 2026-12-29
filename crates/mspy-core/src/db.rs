use crate::{
    codec::{self, udl::Key, udp},
    *,
};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

const SCHEMA: &str = "
CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE partitions (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    kind       TEXT NOT NULL CHECK (kind IN ('phrase', 'dict')),
    name       TEXT NOT NULL,
    source     TEXT NOT NULL CHECK (source IN ('manual', 'system', 'sogou', 'rime', 'msdat', 'text')),
    builtin    INTEGER NOT NULL DEFAULT 0,
    enabled    INTEGER NOT NULL DEFAULT 1,
    priority   INTEGER NOT NULL,
    revision   INTEGER NOT NULL DEFAULT 1,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL
);
CREATE INDEX idx_partitions_kind_prio ON partitions(kind, priority, id);

CREATE TABLE phrase_entries (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    partition_id INTEGER NOT NULL REFERENCES partitions(id) ON DELETE CASCADE,
    code         TEXT NOT NULL,
    text         TEXT NOT NULL,
    rank         INTEGER NOT NULL CHECK (rank BETWEEN 1 AND 9),
    updated_ms   INTEGER NOT NULL,
    UNIQUE(partition_id, code, text)
);
CREATE INDEX idx_phrase_part ON phrase_entries(partition_id, code, rank);
CREATE INDEX idx_phrase_code ON phrase_entries(code);

CREATE TABLE dict_entries (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    partition_id INTEGER NOT NULL REFERENCES partitions(id) ON DELETE CASCADE,
    text         TEXT NOT NULL,
    syllables    TEXT NOT NULL,
    weight       INTEGER,
    UNIQUE(partition_id, text, syllables)
);
CREATE INDEX idx_dict_part ON dict_entries(partition_id, weight DESC, id ASC);
CREATE INDEX idx_dict_key  ON dict_entries(text, syllables);

CREATE TABLE udl_ownership (
    text           TEXT NOT NULL,
    syllables      TEXT NOT NULL,
    user_owned     INTEGER NOT NULL DEFAULT 0,
    suppressed     INTEGER NOT NULL DEFAULT 0,
    emitted_sha256 TEXT,
    PRIMARY KEY (text, syllables)
);
PRAGMA user_version = 1;
";

impl From<rusqlite::Error> for Error {
    fn from(err: rusqlite::Error) -> Self {
        let kind = match err.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => ErrorKind::Busy,
            Some(ErrorCode::ConstraintViolation) => ErrorKind::Conflict,
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => ErrorKind::BadFormat,
            _ => ErrorKind::Io,
        };
        Self::new(kind, format!("本地词库数据库错误：{err}"))
    }
}

fn kind_name(kind: PartitionKind) -> &'static str {
    match kind {
        PartitionKind::Phrase => "phrase",
        PartitionKind::Dict => "dict",
    }
}
fn source_name(source: SourceKind) -> &'static str {
    match source {
        SourceKind::Manual => "manual",
        SourceKind::System => "system",
        SourceKind::Sogou => "sogou",
        SourceKind::Rime => "rime",
        SourceKind::MsDat => "msdat",
        SourceKind::Text => "text",
    }
}
fn source(s: &str) -> Result<SourceKind> {
    Ok(match s {
        "manual" => SourceKind::Manual,
        "system" => SourceKind::System,
        "sogou" => SourceKind::Sogou,
        "rime" => SourceKind::Rime,
        "msdat" => SourceKind::MsDat,
        "text" => SourceKind::Text,
        _ => return Err(codec::bad()),
    })
}
fn name(s: &str) -> Result<&str> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > 256 {
        return Err(invalid("分区名称须为 1–256 个字符"));
    }
    Ok(s)
}
fn integer(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(|_| changed())
}
fn updated(count: usize) -> Result<()> {
    if count == 1 { Ok(()) } else { Err(changed()) }
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Ownership {
    pub user: bool,
    pub suppressed: bool,
    pub emitted: Option<String>,
}
pub(crate) type Owners = BTreeMap<Key, Ownership>;

pub(crate) fn open(root: &Path) -> Result<Connection> {
    let path = root.join("library.db");
    if path.try_exists()? {
        store::regular(&path)?;
    }
    let mut conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA busy_timeout = 3000; PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
    )?;
    let tx = conn.transaction()?;
    match tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? {
        0 => tx.execute_batch(SCHEMA)?,
        1 => (),
        _ => return Err(unsupported("不支持更新版本的本地词库数据库")),
    }
    tx.commit()?;
    Ok(conn)
}

// A command owns one transaction. This also makes creating a partition and
// filling it, or restoring an entire bundle, a single atomic operation.
pub(crate) struct Db<'a>(Transaction<'a>);
impl<'a> Db<'a> {
    pub fn begin(conn: &'a mut Connection) -> Result<Self> {
        Ok(Self(conn.transaction()?))
    }
    pub fn commit(self) -> Result<()> {
        Ok(self.0.commit()?)
    }
    pub fn version(&self) -> Result<i64> {
        Ok(self.0.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }
    fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
            .optional()?)
    }
    fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO meta(key,value) VALUES(?1,?2)
            ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE value<>excluded.value",
            [key, value],
        )?;
        Ok(())
    }
    pub fn settings(&self) -> Result<Settings> {
        match self.meta("settings_json")? {
            None => Ok(Settings::default()),
            Some(json) => serde_json::from_str(&json).map_err(|_| codec::bad()),
        }
    }
    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.set_meta(
            "settings_json",
            &serde_json::to_string(settings).map_err(|_| codec::bad())?,
        )
    }
    pub fn generation(&self) -> Result<u64> {
        self.meta("sync_generation")?
            .as_deref()
            .unwrap_or("0")
            .parse()
            .map_err(|_| codec::bad())
    }
    pub fn set_generation(&self, n: u64) -> Result<()> {
        self.set_meta("sync_generation", &n.to_string())
    }
    pub fn bootstrap(&self, live: Option<&udp::Table>) -> Result<()> {
        if self.builtin()?.is_none() {
            let id =
                self.create_partition(PartitionKind::Phrase, "自建短语", SourceKind::Manual)?;
            self.0.execute(
                "UPDATE partitions SET builtin=1, priority=10 WHERE id=?1",
                [integer(id.0)?],
            )?;
        }
        // A corrupt slot is different from a missing file. Retry seeding once
        // it becomes readable, but never reseed after an empty first run.
        if let Some(live) = live
            && self.meta("seeded_udp")?.is_none()
        {
            let mut group = None;
            let mut insert = self.0.prepare(
                "INSERT INTO phrase_entries(partition_id,code,text,rank,updated_ms)
                VALUES(?1,?2,?3,?4,?5) ON CONFLICT(partition_id,code,text) DO NOTHING",
            )?;
            let now = integer(store::millis()?)?;
            for row in live.rows.iter().filter(|r| !r.preserved()) {
                let id = match group {
                    Some(id) => id,
                    None => {
                        let id = self.create_partition(
                            PartitionKind::Phrase,
                            "系统原有短语",
                            SourceKind::System,
                        )?;
                        group = Some(id);
                        id
                    }
                };
                let p = &row.value;
                insert.execute(params![integer(id.0)?, p.code, p.text, p.rank, now])?;
            }
            self.set_meta("seeded_udp", "1")?;
        }
        Ok(())
    }
    fn builtin(&self) -> Result<Option<PackId>> {
        Ok(self
            .0
            .query_row(
                "SELECT id FROM partitions WHERE kind='phrase' AND builtin=1",
                [],
                |r| r.get::<_, i64>(0).map(|id| PackId(id as u64)),
            )
            .optional()?)
    }
    pub fn kind(&self, id: PackId) -> Result<PartitionKind> {
        let s: String = self
            .0
            .query_row(
                "SELECT kind FROM partitions WHERE id=?1",
                [integer(id.0)?],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(changed)?;
        match s.as_str() {
            "dict" => Ok(PartitionKind::Dict),
            "phrase" => Ok(PartitionKind::Phrase),
            _ => Err(codec::bad()),
        }
    }
    fn require(&self, id: PackId, kind: PartitionKind) -> Result<()> {
        if self.kind(id)? != kind {
            return Err(invalid("分区类型不匹配"));
        }
        Ok(())
    }
    pub fn list_partitions(&self, kind: PartitionKind) -> Result<Vec<Pack>> {
        let mut stmt = self.0.prepare("SELECT id,name,source,builtin,enabled,priority,revision,
            CASE kind WHEN 'phrase' THEN (SELECT COUNT(*) FROM phrase_entries WHERE partition_id=p.id)
            ELSE (SELECT COUNT(*) FROM dict_entries WHERE partition_id=p.id) END
            FROM partitions p WHERE kind=?1 ORDER BY priority,id")?;
        let mut rows = stmt.query([kind_name(kind)])?;
        let mut packs = Vec::new();
        while let Some(r) = rows.next()? {
            packs.push(Pack {
                id: PackId(r.get::<_, i64>(0)? as u64),
                kind,
                name: r.get(1)?,
                source: source(&r.get::<_, String>(2)?)?,
                builtin: r.get(3)?,
                enabled: r.get(4)?,
                priority: r.get(5)?,
                revision: r.get::<_, i64>(6)? as u64,
                words: r.get::<_, i64>(7)? as usize,
                contributed: 0,
            });
        }
        Ok(packs)
    }
    pub fn create_partition(
        &self,
        kind: PartitionKind,
        title: &str,
        source: SourceKind,
    ) -> Result<PackId> {
        let kind = kind_name(kind);
        let priority: i32 = self.0.query_row(
            "SELECT MAX(0,COALESCE(MAX(priority),0)) FROM partitions WHERE kind=?1",
            [kind],
            |r| r.get(0),
        )?;
        let priority = priority
            .checked_add(10)
            .ok_or_else(|| invalid("分区优先级超出范围"))?;
        self.0.execute(
            "INSERT INTO partitions(kind,name,source,priority,created_ms,updated_ms)
            VALUES(?1,?2,?3,?4,?5,?5)",
            params![
                kind,
                name(title)?,
                source_name(source),
                priority,
                integer(store::millis()?)?
            ],
        )?;
        Ok(PackId(self.0.last_insert_rowid() as u64))
    }
    pub fn rename_partition(&self, id: PackId, title: &str) -> Result<()> {
        updated(self.0.execute(
            "UPDATE partitions SET name=?2,updated_ms=?3 WHERE id=?1",
            params![integer(id.0)?, name(title)?, integer(store::millis()?)?],
        )?)
    }
    pub fn set_partition_enabled(&self, id: PackId, enabled: bool) -> Result<()> {
        updated(self.0.execute(
            "UPDATE partitions SET enabled=?2,updated_ms=?3 WHERE id=?1",
            params![integer(id.0)?, enabled, integer(store::millis()?)?],
        )?)
    }
    pub fn set_priority(&self, id: PackId, priority: i32) -> Result<()> {
        updated(self.0.execute(
            "UPDATE partitions SET priority=?2,updated_ms=?3 WHERE id=?1",
            params![integer(id.0)?, priority, integer(store::millis()?)?],
        )?)
    }
    pub fn move_partition(&self, id: PackId, up: bool) -> Result<()> {
        let kind = self.kind(id)?;
        let mut stmt = self
            .0
            .prepare("SELECT id,priority FROM partitions WHERE kind=?1 ORDER BY priority,id")?;
        let mut order = stmt
            .query_map([kind_name(kind)], |r| {
                Ok((PackId(r.get::<_, i64>(0)? as u64), r.get::<_, i32>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let i = order.iter().position(|x| x.0 == id).ok_or_else(changed)?;
        let j = if up {
            i.saturating_sub(1)
        } else {
            (i + 1).min(order.len() - 1)
        };
        if i == j {
            return Ok(());
        }
        // Imported libraries can have tied priorities. Renumber only when
        // swapping the two values would not swap exactly these neighbours.
        if order
            .iter()
            .any(|x| x.0 != id && x.1 == order[i].1 || x.0 != order[j].0 && x.1 == order[j].1)
        {
            order.swap(i, j);
            for (n, (id, _)) in order.into_iter().enumerate() {
                self.set_priority(id, i32::try_from((n + 1) * 10).map_err(|_| codec::bad())?)?;
            }
        } else {
            self.set_priority(id, order[j].1)?;
            self.set_priority(order[j].0, order[i].1)?;
        }
        Ok(())
    }
    pub fn delete_partition(&self, id: PackId) -> Result<()> {
        let builtin: bool = self
            .0
            .query_row(
                "SELECT builtin FROM partitions WHERE id=?1",
                [integer(id.0)?],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(changed)?;
        if builtin {
            return Err(invalid("内置「自建短语」分区不可删除，可清空或停用"));
        }
        updated(
            self.0
                .execute("DELETE FROM partitions WHERE id=?1", [integer(id.0)?])?,
        )
    }
    pub fn list_all_phrases(&self) -> Result<Vec<PhraseRow>> {
        let mut stmt = self.0.prepare(
            "SELECT e.id,p.id,p.name,p.source,p.enabled,e.code,e.text,e.rank,
            p.enabled AND SUM(p.enabled) OVER (PARTITION BY e.code,e.rank)>1
            FROM phrase_entries e JOIN partitions p ON p.id=e.partition_id WHERE p.kind='phrase'
            ORDER BY p.priority,p.id,e.code,e.rank,e.id",
        )?;
        let mut rows = stmt.query([])?;
        let mut phrases = Vec::new();
        while let Some(r) = rows.next()? {
            phrases.push(PhraseRow {
                id: RowId(r.get::<_, i64>(0)? as u64),
                group_id: PackId(r.get::<_, i64>(1)? as u64),
                group_name: r.get(2)?,
                group_source: source(&r.get::<_, String>(3)?)?,
                enabled: r.get(4)?,
                phrase: Phrase {
                    code: r.get(5)?,
                    text: r.get(6)?,
                    rank: r.get(7)?,
                },
                conflict: r.get(8)?,
            });
        }
        Ok(phrases)
    }
    pub fn put_phrase(
        &self,
        id: Option<RowId>,
        group: Option<PackId>,
        value: Phrase,
    ) -> Result<()> {
        let group = match group {
            Some(group) => group,
            None => self.builtin()?.ok_or_else(changed)?,
        };
        self.require(group, PartitionKind::Phrase)?;
        let p = udp::normalize(value)?;
        let conflict: bool = self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM phrase_entries
            WHERE partition_id=?1 AND code=?2 AND (rank=?3 OR text=?4) AND id IS NOT ?5)",
            params![
                integer(group.0)?,
                p.code,
                p.rank,
                p.text,
                id.map(|x| integer(x.0)).transpose()?
            ],
            |r| r.get(0),
        )?;
        if conflict {
            return Err(Error::new(
                ErrorKind::Conflict,
                "分区内短语重复或该编码的候选位置已被占用",
            ));
        }
        let now = integer(store::millis()?)?;
        if let Some(id) = id {
            updated(self.0.execute("UPDATE phrase_entries SET partition_id=?1,code=?2,text=?3,rank=?4,updated_ms=?5 WHERE id=?6",
                params![integer(group.0)?,p.code,p.text,p.rank,now,integer(id.0)?])?)
        } else {
            updated(self.0.execute(
                "INSERT INTO phrase_entries(partition_id,code,text,rank,updated_ms)
                VALUES(?1,?2,?3,?4,?5)",
                params![integer(group.0)?, p.code, p.text, p.rank, now],
            )?)
        }
    }
    pub fn delete_phrases(&self, ids: Vec<RowId>) -> Result<()> {
        let mut stmt = self.0.prepare("DELETE FROM phrase_entries WHERE id=?1")?;
        for id in ids.into_iter().collect::<HashSet<_>>() {
            updated(stmt.execute([integer(id.0)?])?)?;
        }
        Ok(())
    }
    pub fn list_dict_words(&self, id: PackId) -> Result<Vec<WordRow>> {
        self.require(id, PartitionKind::Dict)?;
        let mut stmt = self.0.prepare(
            "SELECT id,text,syllables,weight FROM dict_entries
            WHERE partition_id=?1 ORDER BY weight DESC NULLS LAST,id",
        )?;
        Ok(stmt
            .query_map([integer(id.0)?], |r| {
                Ok(WordRow {
                    id: RowId(r.get::<_, i64>(0)? as u64),
                    word: Word {
                        text: r.get(1)?,
                        syllables: r
                            .get::<_, String>(2)?
                            .split(' ')
                            .map(str::to_owned)
                            .collect(),
                        weight: r.get(3)?,
                    },
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    // Stop reading in weight order when the native file is full. Check for
    // ownership by other enabled partitions via idx_dict_key, including
    // those whose lower-priority rows we will never need to materialize.
    pub fn visit_keys(&self, id: PackId, mut visit: impl FnMut(Key, bool) -> bool) -> Result<()> {
        let mut stmt = self.0.prepare(
            "SELECT d.text,d.syllables,NOT EXISTS (
                SELECT 1 FROM dict_entries other JOIN partitions p ON p.id=other.partition_id
                WHERE other.text=d.text AND other.syllables=d.syllables
                AND other.partition_id<>d.partition_id AND p.kind='dict' AND p.enabled=1
            ) FROM dict_entries d WHERE d.partition_id=?1
            ORDER BY d.weight DESC NULLS LAST,d.id",
        )?;
        let mut rows = stmt.query([integer(id.0)?])?;
        while let Some(r) = rows.next()? {
            if !visit(key(r)?, r.get(2)?) {
                break;
            }
        }
        Ok(())
    }
    pub fn count_managed(&self) -> Result<usize> {
        let count: i64 = self.0.query_row(
            "SELECT COUNT(*) FROM (
                SELECT d.text,d.syllables FROM dict_entries d
                JOIN partitions p ON p.id=d.partition_id
                WHERE p.enabled=1 AND p.kind='dict' AND NOT EXISTS (
                    SELECT 1 FROM udl_ownership o WHERE o.text=d.text AND o.syllables=d.syllables
                    AND (o.suppressed=1 OR o.user_owned=1)
                ) GROUP BY d.text,d.syllables
            )",
            [],
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }
    pub fn put_word(&self, pack: PackId, id: Option<RowId>, word: Word) -> Result<()> {
        self.require(pack, PartitionKind::Dict)?;
        Key::from_word(&word)?;
        let syllables = word.syllables.join(" ");
        if let Some(id) = id {
            updated(self.0.execute(
                "UPDATE dict_entries SET text=?2,syllables=?3,weight=?4
                WHERE partition_id=?1 AND id=?5",
                params![
                    integer(pack.0)?,
                    word.text,
                    syllables,
                    word.weight,
                    integer(id.0)?
                ],
            )?)
        } else {
            updated(self.0.execute(
                "INSERT INTO dict_entries(partition_id,text,syllables,weight)
                VALUES(?1,?2,?3,?4)",
                params![integer(pack.0)?, word.text, syllables, word.weight],
            )?)
        }
    }
    pub fn delete_words(&self, pack: PackId, ids: Vec<RowId>) -> Result<()> {
        self.require(pack, PartitionKind::Dict)?;
        let mut stmt = self
            .0
            .prepare("DELETE FROM dict_entries WHERE partition_id=?1 AND id=?2")?;
        for id in ids.into_iter().collect::<HashSet<_>>() {
            updated(stmt.execute([integer(pack.0)?, integer(id.0)?])?)?;
        }
        Ok(())
    }
    fn bump(&self, id: PackId) -> Result<()> {
        updated(self.0.execute(
            "UPDATE partitions SET revision=revision+1,updated_ms=?2 WHERE id=?1",
            params![integer(id.0)?, integer(store::millis()?)?],
        )?)
    }
    pub fn replace_partition_phrases(&self, id: PackId, phrases: &[Phrase]) -> Result<()> {
        self.require(id, PartitionKind::Phrase)?;
        self.0.execute(
            "DELETE FROM phrase_entries WHERE partition_id=?1",
            [integer(id.0)?],
        )?;
        self.insert_phrases(id, phrases)?;
        self.bump(id)
    }
    pub fn insert_phrases(&self, id: PackId, phrases: &[Phrase]) -> Result<()> {
        self.require(id, PartitionKind::Phrase)?;
        let now = integer(store::millis()?)?;
        let mut insert = self.0.prepare(
            "INSERT INTO phrase_entries(partition_id,code,text,rank,updated_ms)
            VALUES(?1,?2,?3,?4,?5)",
        )?;
        for p in phrases {
            let p = udp::normalize(p.clone())?;
            insert.execute(params![integer(id.0)?, p.code, p.text, p.rank, now])?;
        }
        Ok(())
    }
    pub fn replace_partition_words(&self, id: PackId, words: &[Word]) -> Result<()> {
        self.require(id, PartitionKind::Dict)?;
        self.0.execute(
            "DELETE FROM dict_entries WHERE partition_id=?1",
            [integer(id.0)?],
        )?;
        self.insert_words(id, words)?;
        self.bump(id)
    }
    pub fn insert_words(&self, id: PackId, words: &[Word]) -> Result<()> {
        self.require(id, PartitionKind::Dict)?;
        let mut insert = self.0.prepare(
            "INSERT INTO dict_entries(partition_id,text,syllables,weight)
            VALUES(?1,?2,?3,?4)",
        )?;
        for w in words {
            Key::from_word(w)?;
            insert.execute(params![
                integer(id.0)?,
                w.text,
                w.syllables.join(" "),
                w.weight
            ])?;
        }
        Ok(())
    }
    pub fn load_ownership(&self) -> Result<Owners> {
        let mut result = Owners::new();
        let mut stmt = self.0.prepare(
            "SELECT text,syllables,user_owned,suppressed,emitted_sha256 FROM udl_ownership",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            result.insert(
                key(r)?,
                Ownership {
                    user: r.get(2)?,
                    suppressed: r.get(3)?,
                    emitted: r.get(4)?,
                },
            );
        }
        Ok(result)
    }
    pub fn save_ownership(&self, rows: &Owners) -> Result<()> {
        self.0.execute("DELETE FROM udl_ownership", [])?;
        let mut insert = self.0.prepare(
            "INSERT INTO udl_ownership(text,syllables,user_owned,suppressed,emitted_sha256)
            VALUES(?1,?2,?3,?4,?5)",
        )?;
        for (key, o) in rows {
            insert.execute(params![
                key.text,
                key.word()?.syllables.join(" "),
                o.user,
                o.suppressed,
                o.emitted
            ])?;
        }
        Ok(())
    }
}
fn key(row: &rusqlite::Row<'_>) -> Result<Key> {
    Ok(Key {
        text: row.get(0)?,
        ids: row
            .get::<_, String>(1)?
            .split(' ')
            .map(codec::udl::syllable_id)
            .collect::<Result<_>>()?,
    })
}
