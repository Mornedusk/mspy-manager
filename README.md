# MSPY Manager · 微软拼音词库管理器

基于 **Rust + GPUI 0.3.0** 构建的 Windows 11 原生微软拼音输入法管理工具。绿色单文件（约 7 MB、零非系统 DLL 依赖）、Direct3D 11 + DirectWrite 原生渲染、Win11 Fluent / Mica 外观。

## 核心特性

- **自定义短语（UDP / `ChsPinyinEUDPv1.lex`）**
  - 完整增删改查、瞬时搜索（`Ctrl+K`）、十万级词条虚拟滚动（`uniform_list`）、同码同位冲突高亮。
  - 支持导入与导出：微软官方 `.dat`（`mschxudp`）、搜狗短语 TXT、Rime TSV、纯文本 TXT。
  - 完整支持中文输入法组合态编辑（`EntityInputHandler`）。
- **可逆词库包管理（UDL / `ChsPinyinUDL.dat`）**
  - 支持导入搜狗细胞词库（`.scel`）、Rime（`.dict.yaml` / TSV，兼容雾凇 `stem` 与百分比权重）、纯文本词表与微软 `.dat`。
  - 内置离线汉字注音与常见多音词消歧表，多音词需用户确认后导入。
  - 独立词库包启停、更新与卸载：记录词条归属并校验指纹，**卸载或更新词库包时绝不误删系统自学习词条**。
- **候选词与输入历史**
  - 查看并一键取消微软拼音置顶词（`ChsPinyinPinnedCands.dat`）与屏蔽词（`ChsPinyinDeletedCands.dat`）。
  - 查看输入历史占用并支持带快照保护的一键清理（`ChsPinyinIH.dat`）。
- **时光机快照与防损坏机制**
  - 每次写入前自动创建带 SHA-256 校验的快照，手动快照永久保留，自动快照按策略滚动清理。
  - 跨会话文件锁 + `pending.json` 崩溃恢复日志 + 预映像校验 + `ReplaceFileW` 原子替换 + `FILETIME` 递增以触发重载判定。
- **Win11 原生体验 & 全局快录**
  - 自适应系统浅色 / 深色主题、系统强调色（WCAG 4.5:1 对比度兜底）、高对比度模式、主窗口 Mica 云母与快录浮窗 Acrylic 亚克力。
  - 全局快捷键 `Alt+Shift+P`（或 `--quick-add`）唤出极简快录浮窗，支持系统托盘常驻（`--tray`）与单实例转发。

## 工作区架构

```text
crates/
├── mspy-core/   # 纯同步零 unsafe 核心引擎：5 套微软拼音二进制编解码、多格式导入导出、离线注音、可逆词库归属、快照与崩溃恢复
├── mspy-win/    # Windows 11 原生适配：原子替换与防 TOCTOU、DWM 云母/亚克力、异步 STA 文件对话框、单实例 IPC、全局快捷键与托盘
├── mspy-ui/     # 零 unsafe GPUI 0.3.0 原生 Fluent 界面、IME 感知输入框与十万级虚拟列表
└── mspy-app/    # 轻量可执行入口（CLI 参数解析与单实例移交）
docs/
├── architecture.md   # 架构设计、接口契约与 Fluent 设计规范
├── mspy-protocol.md  # Win11 微软拼音二进制格式与重载实测规范
└── audit-report.md   # 独立对抗式代码审计报告
```

## 本地构建

环境要求：Windows 11 x64、Rust（edition 2024）、Visual Studio 2022 Build Tools（MSVC + Windows 11 SDK，含 `rc.exe` 与 `fxc.exe`）。

```powershell
# 运行全量检查与测试
cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings
cargo test --workspace --locked --target x86_64-pc-windows-msvc

# 构建绿色单文件 Release（输出位于 target\x86_64-pc-windows-msvc\release\mspy.exe）
cargo build --release --locked --target x86_64-pc-windows-msvc -p mspy-app --bin mspy
```

## 启动参数

- `mspy.exe`：打开主窗口
- `mspy.exe --quick-add`：直接唤出快速添加短语浮窗
- `mspy.exe --tray`：静默托盘常驻运行
