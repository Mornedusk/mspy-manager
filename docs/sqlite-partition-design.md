# SQLite 分区词库存储与同步架构设计

**状态**：架构设计定稿（2026-12-29）  
**目标**：将 `mspy-core` 底层本地存储从零散 JSONL 升级为静态内置 **SQLite（`rusqlite 0.44.0` + `bundled`，WAL 模式）**，让**自定义短语（UDP）**与**用户词库（UDL）**全部成为带来源标签、优先级与单条 CRUD 能力的一等公民独立分区，同时将发布版绿色单文件体积控制在 ~8 MiB、零外部 DLL 依赖。

---

## 1. 核心架构模型：分层本地主库 → 确定性编译器 → 微软拼音

```text
  外部词库导入 (.scel / .dict.yaml / .dat / .txt)
         │  (自动识别 SourceKind，落入独立分区)
         ▼
  ┌──────────────────────────────────────────────────────┐
  │  本地 SQLite 主库 (<LocalAppData>\MSPYManager\library.db) │
  │  ├── partitions       (短语分区 + 词库分区，含来源/开关/优先级) │
  │  ├── phrase_entries   (分区内短语单条 CRUD，500字多行支持)   │
  │  ├── dict_entries     (分区内词条单条 CRUD，百万级索引查询)  │
  │  ├── udl_ownership    (线上自学习指纹保护表)                 │
  │  └── meta             (应用设置与同步状态)                   │
  └──────────┬──────────────────────────────┬────────────┘
             │ 确定性合并编译                  │ 整包换机迁移 (.mspy.json)
             ▼                              ▼
  Windows 微软拼音目标文件             便携单文件备份 / 跨机还原
  ├── ChsPinyinEUDPv1.lex (UDP)       (完整保留所有分区、来源、
  └── ChsPinyinUDL.dat    (UDL Top20k)  优先级、开关与全部词条)
```

### 关键不变量
1. **本地修改即落库（SQLite WAL 事务）**：所有分区管理、单条增删改查、外部导入均通过原子 SQLite 事务即时持久到 `library.db`，永不因崩溃丢失编辑成果；顶部「立即生效（`Ctrl+S`）」负责将**已启用分区编译并原子下发到 Windows 微软拼音**，界面实时对比编译产物与系统当前文件以准确显示待同步状态。
2. **零 `unsafe` 边界不变**：`rusqlite` 仅由 `mspy-core` 依赖，`mspy-core` 保持 `#![forbid(unsafe_code)]`，`mspy-win` 与 `mspy-ui` 仍完全不接触本地数据库文件。
3. **两类导入导出彻底分离**：
   - **外部词库导入**：将搜狗 `.scel` / Rime `.dict.yaml` / 微软 `.dat` / 纯文本导入为**独立命名分区**（自动标注来源标签），或以原子事务原地更新指定分区。
   - **整包换机迁移（`.mspy.json`）**：导出/导入本软件维护的**全部分区结构 + 词条 + 设置**，换电脑一键还原全部层次，重复导入幂等。

---

## 2. SQLite 数据表设计（`PRAGMA user_version = 1`）

启用 `PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 3000;`。

```sql
CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE partitions (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    kind       TEXT NOT NULL CHECK (kind IN ('phrase', 'dict')),
    name       TEXT NOT NULL,
    source     TEXT NOT NULL CHECK (source IN ('manual', 'system', 'sogou', 'rime', 'msdat', 'text')),
    builtin    INTEGER NOT NULL DEFAULT 0, -- 1 表示受保护的默认「自建短语」分区
    enabled    INTEGER NOT NULL DEFAULT 1,
    priority   INTEGER NOT NULL,           -- 数值越小优先级越高（10, 20, 30...）
    revision   INTEGER NOT NULL DEFAULT 1,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL
);
CREATE INDEX idx_partitions_kind_prio ON partitions(kind, priority, id);

CREATE TABLE phrase_entries (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    partition_id INTEGER NOT NULL REFERENCES partitions(id) ON DELETE CASCADE,
    code         TEXT NOT NULL,
    text         TEXT NOT NULL,            -- 支持 \n 与空行，1..=500 UTF-16 单元
    rank         INTEGER NOT NULL CHECK (rank BETWEEN 1 AND 9),
    updated_ms   INTEGER NOT NULL,
    UNIQUE(partition_id, code, text)
);
CREATE INDEX idx_phrase_part ON phrase_entries(partition_id, code, rank);
CREATE INDEX idx_phrase_code ON phrase_entries(code);

CREATE TABLE dict_entries (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    partition_id INTEGER NOT NULL REFERENCES partitions(id) ON DELETE CASCADE,
    text         TEXT NOT NULL,            -- 2..=12 BMP 汉字
    syllables    TEXT NOT NULL,            -- 空格分隔的 413 音节表合法拼音
    weight       INTEGER,                  -- 可选词频/权重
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
```

### 默认分区初始化（首次运行自动引导）
- 自动创建受保护内置分区 **`自建短语`**（`kind='phrase', source='manual', builtin=1, priority=10`），作为快速添加（Quick Add）与手动新建短语的默认归属分区。
- 首次启动时若本机 `ChsPinyinEUDPv1.lex` 已有存量短语且 `meta.seeded_udp` 未置位，将其无损导入为独立分区 **`系统原有短语`**（`kind='phrase', source='system', priority=20`），确保老用户的既有短语一个不丢且与后续导入分组隔离。

---

## 3. 确定性合并编译与冲突优先级规则

### 3.1 短语分区 → `ChsPinyinEUDPv1.lex`（UDP）
1. 按 `priority ASC, id ASC` 遍历所有 `kind='phrase' AND enabled=1` 的分区。
2. 跨分区出现完全相同的 `(code, text)` 时，高优先级分区去重保留；出现相同 `(code, rank)` 但不同 `text` 时，在界面标记冲突徽章并标明各自所属分区，编译输出时按分区优先级稳定排序（高优先级靠前）。
3. 停用或删除任意导入分组（如「搜狗短语」），仅级联清理该分区的 `phrase_entries`，对「自建短语」和其他分组零影响。
4. 保留系统原文件中的隐藏记录与双拼扩展头字节。

### 3.2 词库分区 → `ChsPinyinUDL.dat`（智能 Top-20,000 编译器）
微软拼音 UDL 存在 20,000 条记录硬上限（含墓碑 `0xAA`）。本地 SQLite 允许存放几十万词条，编译下发时遵循严格顺序：
1. **绝对保护自学习词**：读取当前 `ChsPinyinUDL.dat`，核对 `udl_ownership`；任何无记录或 60 字节 SHA-256 发生变化的词条立即升级为 `user_owned = 1`，永不删除；已被用户或输入法删除的词条标记 `suppressed = 1`，不强行复活。
2. **回收失效托管词**：仅移除未改动且不再属于任何已启用高优先级集合的托管词条。
3. **按优先级精选 Top-N**：计算可用余量 `headroom = 20_000 - surviving_live_count`；按 `partitions.priority ASC, partitions.id ASC`、分区内按 `weight DESC NULLS LAST, id ASC` 选取唯一词条填充至 `headroom`。
4. **超限友好提示**：若本地已启用词条总数超出 `headroom`，**不报错阻断**，而是自动精选最高优先级词条写入微软拼音，并在状态栏清晰告知已同步条数与本地保留余量。

---

## 4. 跨 Crate 公共契约扩展（`mspy-core/src/api.rs`）

- 新增枚举：
  - `PartitionKind { Phrase, Dict }`
  - `SourceKind { Manual, System, Sogou, Rime, MsDat, Text }`
- 结构体增强：
  - `Pack` 增加 `kind: PartitionKind`、`source: SourceKind`、`priority: i32`、`builtin: bool`
  - `PhraseRow` 增加 `group_id: PackId`、`group_name: String`、`group_source: SourceKind`、`enabled: bool`
  - 新增 `WordRow { id: RowId, word: Word }`（支撑词库分区内微秒级单条 CRUD）
  - `ViewData` 增加 `phrase_groups: Arc<[Pack]>`，与 `packs: Arc<[Pack]>` 统一用 `Pack` 表达分区元数据
- 新增命令：
  - `CreatePartition { kind: PartitionKind, name: String }`
  - `RenamePartition { id: PackId, name: String }`
  - `MovePartition { id: PackId, up: bool }`
  - `PutPhrase { id: Option<RowId>, group: Option<PackId>, value: Phrase }`
  - `PutWord { pack: PackId, id: Option<RowId>, text: String, code: Option<String>, weight: Option<u32> }`
  - `DeleteWords { pack: PackId, ids: Vec<RowId> }`
  - `Target` 增加 `NewPhraseGroup(String)`（外部短语导入可新建命名短语分组或更新已有短语分组）
- 迁移包（`.mspy.json` schema v2，向后兼容 v1）：
  - 完整导出/导入所有 `phrase_groups` + `packs`（含 `name`, `kind`, `source`, `enabled`, `priority`, 全部词条）+ `settings`。

---

## 5. UI 交互映射（Win11 Fluent 极简分区体验）

1. **自定义短语页**：
   - 顶部增加清爽的**短语分区筛选条**（`全部` + 各分区胶囊含来源徽章与条数），支持切换查看全部或单一分区；
   - 增加「管理分组」抽屉/面板（新建自定义分组、重命名、开关启停、上移/下移优先级、重新导入覆盖、整组删除）；
   - 新建/编辑短语抽屉增加「所属分组」选择器，默认落入当前选中分组或「自建短语」。
2. **词库包页**：
   - 顶部支持「＋ 新建自建词库」、「＋ 导入外部词库」、「导出合并词库」；
   - 每张词库分区卡片展示：**来源标签徽章**（`搜狗` / `Rime` / `微软 .dat` / `纯文本` / `自建`）、**优先级顺序与 `↑`/`↓` 调序按钮**、启用开关、词条总数与独有贡献数、**浏览与编辑**、重命名、更新、删除；
   - 点进「浏览与编辑」后，支持**内联添加新词条（留空拼音自动离线注音）**、行内编辑词条/拼音/权重、以及单条删除！
3. **设置 → 数据迁移**：
   - 「导出迁移包（`.mspy.json`）」与「导入迁移包」完整保存与恢复所有短语分区和词库分区的层次结构。
