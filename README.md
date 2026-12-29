# MSPY Manager · 微软拼音词库管理器

基于 **Rust + GPUI 0.3.0** 构建的 Windows 11 原生微软拼音输入法管理工具。绿色单文件（约 7 MB、零非系统 DLL 依赖）、Direct3D 11 + DirectWrite 原生渲染、Win11 Fluent / Mica 外观。

## 核心特性

- **自定义短语（UDP / `ChsPinyinEUDPv1.lex`）**
  - 完整增删改查、瞬时搜索（`Ctrl+K`）、十万级词条虚拟滚动（`uniform_list`）、同码同位冲突高亮。
  - 支持最高 **500 字多行段落与空行**，完整支持中文输入法组合态编辑（`EntityInputHandler`）。
  - 支持导入与导出：微软官方 `.dat`（`mschxudp`）、搜狗短语 TXT、Rime TSV、纯文本 TXT。
- **可逆词库包管理（UDL / `ChsPinyinUDL.dat`）**
  - 支持导入搜狗细胞词库（`.scel`）、Rime（`.dict.yaml` / TSV，兼容雾凇 `stem` 与百分比权重）、纯文本词表与微软 `.dat`，并支持导出词库（`.dat` / Rime `.tsv` / 纯文本 `.txt`）。
  - 内置离线汉字注音与常见多音词消歧表，多音词需用户确认后导入。
  - 独立词库包启停、更新与卸载：记录词条归属并校验指纹，**卸载或更新词库包时绝不误删系统自学习词条**。
- **整包换机迁移（`.mspy.json`）**
  - 一键将本软件维护的全部自定义短语（含多行段落）、词库包（含启停状态）与应用设置导出为单个 `.mspy.json` 迁移包；在另一台 Windows 电脑导入即可无缝继续使用。
- **候选词与输入历史**
  - 查看并一键取消微软拼音置顶词（`ChsPinyinPinnedCands.dat`）与屏蔽词（`ChsPinyinDeletedCands.dat`），查看并清理输入历史（`ChsPinyinIH.dat`）。
- **Win11 原生体验 & 全局快录**
  - 自适应系统浅色 / 深色主题、系统强调色（WCAG 4.5:1 对比度兜底）、高对比度模式、主窗口 Mica 云母、实底圆角快速添加浮窗。
  - 全局快捷键 `Alt+Shift+P`（或 `--quick-add`）唤出多行快录浮窗，支持系统托盘常驻（`--tray`）与单实例转发。
  - 跨会话文件锁 + `pending.json` 崩溃恢复日志 + `ReplaceFileW` 原子替换 + `FILETIME` 递增以保障写入安全。

## 工作区架构

```text
crates/
├── mspy-core/   # 纯同步零 unsafe 核心引擎：5 套微软拼音二进制编解码、多格式导入导出、离线注音、可逆词库归属、换机迁移包与原子提交日志
├── mspy-win/    # Windows 11 原生适配：原子替换与防 TOCTOU、DWM 云母/圆角、异步 STA 文件对话框、单实例 IPC、全局快捷键与托盘
├── mspy-ui/     # 零 unsafe GPUI 0.3.0 原生 Fluent 界面、IME 感知多行输入框与十万级虚拟列表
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
- `mspy.exe --quick-add`：直接唤出快速添加短语浮窗（支持多行与空行，最多 500 字）
- `mspy.exe --tray`：静默托盘常驻运行
