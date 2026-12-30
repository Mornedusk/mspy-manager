# MSPY Manager · 微软拼音词库管理器

[![License: MITNC-1.1](https://img.shields.io/badge/License-MITNC--1.1-red.svg)](LICENSE)

基于 **Rust + GPUI 0.3.0 + 内置 SQLite** 构建的 Windows 11 原生微软拼音输入法管理工具。绿色单文件（约 8 MiB、零外部 DLL 依赖）、Direct3D 11 + DirectWrite 原生渲染、Win11 Fluent / Mica 外观。

## 核心架构与特性

- **统一自有内部范式 + SQLite 分区主库（`<LocalAppData>\MSPYManager\library.db`）**
  - 外部词库格式（`.scel`、`.dict.yaml`、`.dat`、`.txt`）仅存在于导入/导出边界；导入入口一次性转化为软件唯一内部范式，按 `partition_id` 外键 + 独立唯一约束物理隔离。
  - 更新或删除任一导入源均走单事务精准替换/级联清理，绝不与其他分区撞车，也不误伤手写内容与微软自学习词条。
- **自定义短语分区（UDP / `ChsPinyinEUDPv1.lex`）**
  - 支持多分区管理（内置受保护「自建短语」、首次运行自动导入「系统原有短语」、外部导入独立建组、新建/重命名/启停/调优先级/整组删除）。
  - 支持最高 **500 字多行段落与空行**，完整支持中文 IME 组合态输入（`EntityInputHandler`）、十万级虚拟列表瞬时搜索（`Ctrl+K`）与跨分区冲突高亮。
  - 支持导入/导出微软 `.dat`、搜狗短语 TXT、Rime TSV、纯文本 TXT。
- **用户词库分区（UDL / `ChsPinyinUDL.dat`）**
  - 支持新建自建词库或导入搜狗细胞词库（`.scel`）、Rime（`.dict.yaml` / TSV，兼容雾凇 `stem` 与 `%` 权重）、纯文本与微软 `.dat`，自动标注来源徽章（`自建` / `搜狗` / `Rime` / `微软 .dat` / `纯文本`）。
  - 支持分区启停、优先级排序（`↑`/`↓`）、重命名、原地更新、卸载，以及**点进分区直接做单条词增删改查**（留空拼音自动离线注音）。
  - **智能 Top 20,000 编译器**：本地 SQLite 可安全保存几十万词，同步到微软拼音时按分区优先级与词频自动精选前 20,000 词下发，并以 60 字节 SHA-256 指纹绝对保护系统自学习词条。
- **整包换机迁移（`.mspy.json`）**
  - 一键将本软件维护的全部短语分区、词库分区（含来源、优先级、启停状态与全部词条）及设置打包为单个 `.mspy.json` 文件，在新电脑导入即可原样恢复继续使用（重复导入幂等）。
- **候选词、输入历史与 Win11 原生体验**
  - 查看并一键取消微软拼音置顶词（`ChsPinyinPinnedCands.dat`）与屏蔽词（`ChsPinyinDeletedCands.dat`），查看并清理输入历史（`ChsPinyinIH.dat`）。
  - 自适应系统浅色/深色/高对比度与强调色、主窗口 Mica 云母、**实底圆角 500 字多行快速添加浮窗（`Alt+Shift+P` / `--quick-add`）**、默认开启**关闭窗口隐藏到系统托盘后台运行**（点 `×` 不退出，右键托盘菜单可彻底退出）与单实例转发。

## 工作区结构

```text
crates/
├── mspy-core/   # 纯同步零 unsafe 核心引擎：内置 SQLite 分区主库、5 套微软拼音二进制编解码、多格式导入导出、离线注音、Top-20k 编译器与迁移包
├── mspy-win/    # Windows 11 原生适配：原子替换与防 TOCTOU、DWM 云母/圆角、异步 STA 文件对话框、单实例 IPC、全局快捷键与托盘
├── mspy-ui/     # 零 unsafe GPUI 0.3.0 原生 Fluent 界面、IME 感知多行输入框、分区管理与十万级虚拟列表
└── mspy-app/    # 轻量可执行入口（CLI 参数解析与单实例移交）
docs/
├── architecture.md           # 架构设计、接口契约与 Fluent 设计规范
├── mspy-protocol.md          # Win11 微软拼音二进制格式与重载实测规范
├── sqlite-partition-design.md # SQLite 分区词库存储与同步架构设计
└── audit-report.md           # 独立对抗式代码审计报告
```

## 本地构建

环境要求：Windows 11 x64、Rust（edition 2024）、Visual Studio 2022 Build Tools（MSVC + Windows 11 SDK，含 `rc.exe` 与 `fxc.exe`）。

```powershell
cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings
cargo test --workspace --locked --target x86_64-pc-windows-msvc
cargo build --release --locked --target x86_64-pc-windows-msvc -p mspy-app --bin mspy
```

## 启动参数

- `mspy.exe`：打开主窗口
- `mspy.exe --quick-add`：直接唤出实底圆角多行快速添加浮窗（支持 500 字换行与空行）
- `mspy.exe --tray`：静默托盘常驻运行

## 许可证

本项目采用 **MIT + No Capture License (MITNC-1.1)**（`LicenseRef-MITNC-1.1`，源码可用协议 / Source-Available License，非 OSI 开源协议），详见 [LICENSE](LICENSE)。

- 对所有非排除方（个人、团队、企业与研究者）：可自由免费使用、修改、分发与商用（同 MIT 授权）。
- 对触发协议第 2 条行为条款的排除方 AI 实验室（利用公开作品训练通用模型同时实施不对称研究限制或 VIP 门控）：明确保留包括文本与数据挖掘（TDM，含 EU 2019/790 Art. 4(3)）在内的全部权利。
