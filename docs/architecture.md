# Microsoft Pinyin Manager · Windows 11 architecture

**Decision, 2026-12-29**

Ship one x64 MSVC executable with GPUI 0.3.0, its matching platform crate and custom Fluent controls. Four workspace members share a synchronous, testable core. One worker thread serializes data changes. Only the Windows adapter can modify live IME files. The name `mspy-ime` in earlier planning refers to **`mspy-win`** here. There is no fifth crate.

The small executable, instant launch and smooth 100k-row list are **targets pending measurement**. One executable means no app-supplied runtime DLLs or asset directory. Windows system libraries, graphics drivers and installed fonts remain runtime dependencies. User data, settings and snapshots necessarily live outside the executable.

## 1. What to install and pin

Verification used the [live GPUI registry](https://crates.io/api/v1/crates/gpui), checksum-verified release archives and the [upstream API overview](https://docs.rs/gpui/0.3.0/gpui/). The four GPUI packages checked below all record upstream commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`. Build against the published versions, with a committed workspace `Cargo.lock`.

| Package or tool | Verified behavior and decision |
|---|---|
| [gpui 0.3.0](https://crates.io/crates/gpui/0.3.0) | Latest stable, published 2026-12-09. Edition 2024. Registry `rust_version` is null. Upstream explicitly tracks latest stable and promises no MSRV. Edition support alone does not establish an MSRV. Use stable MSVC, record the passing toolchain in CI. |
| [gpui_platform 0.3.0](https://crates.io/crates/gpui_platform/0.3.0) | Separate application factory. Its Windows target selects [gpui_platform_windows 0.3.0](https://crates.io/crates/gpui_platform_windows/0.3.0) and enables GPUI's `windows-manifest`. The platform default `multithreaded` targets web. |
| [Windows platform](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform_windows/src) | DirectWrite text, Direct3D 11 and DirectComposition via [gpui_renderer_d3d11 0.3.0](https://crates.io/crates/gpui_renderer_d3d11/0.3.0). No Blade, Vulkan setup or DXC step in this Windows path. |
| [GPUI build script](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui/build.rs) | Default features are `font-kit`, `wayland`, `x11`, `windows-manifest`. Keep only the last. It invokes `embed-resource` with a required manifest and SDK resource compiler. Supplied manifest requests asInvoker, PerMonitorV2, segment heap and common controls v6. Inspect the final PE resource, avoid duplicate manifest IDs. Leave screen capture, hot reload, inspector, profiler and test support off for shipping. GPUI hot reload concerns debug UI development, separate from IME reload. |
| [Renderer build script](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_renderer_d3d11/build.rs) | Native Windows debug and release builds compile eight vertex/pixel shader pairs with SDK **fxc.exe**, profiles `vs_4_1`, `ps_4_1`. SDK autodetection via `find_msvc_tools`, or set `GPUI_FXC_PATH` to the full executable path. `GPUI_SHADERS_DIR` overrides compilation and must contain all 16 matching .cso files from a trusted same-source Windows build. Non-Windows debug placeholders cannot render. No runtime shader files to ship. |

**Host preflight passed.** Windows build 26300, stable `rustc` and Cargo 1.101.0, `x86_64-pc-windows-msvc`. An initial scan found no registered tools. At final verification `vswhere` reported complete VS Build Tools 2022 17.14.47, MSVC 14.44.35207 and SDK 10.0.26100.0 with x64 **rc.exe and fxc.exe** present. This research did not install software. On a fresh host install [Microsoft C++ Build Tools, Desktop development with C++](https://learn.microsoft.com/en-us/windows/dev-environment/rust/setup) including MSVC x64/x86 tools, linker, Windows 11 SDK libraries, headers and both compilers. Verify in x64 Developer PowerShell.

**Local smoke test.** SDK fxc compiled all 16 shaders from the checksum-verified 0.3.0 renderer release at /O3, producing 70,616 bytes of shader objects. The upstream shader emitted nonfatal X3571 warnings for potential negative pow inputs. An empty Rust GUI-subsystem executable linked with +crt-static, and dumpbin showed only Windows system dependencies. These probes establish compiler availability. A full GPUI build and its final PE dependencies remain untested.

```powershell
rustc -Vv
& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
Get-Command cl.exe,link.exe,rc.exe
Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\fxc.exe"
# Only if autodiscovery fails, point GPUI_FXC_PATH at a verified result.
```

### Workspace manifest for the scaffold owner

```toml
[workspace]
resolver = "3"
members = ["crates/mspy-core", "crates/mspy-win", "crates/mspy-ui", "crates/mspy-app"]
default-members = ["crates/mspy-app"]

[workspace.package]
edition = "2024"
version = "0.1.0"
publish = false

[workspace.dependencies]
mspy-core = { path = "crates/mspy-core" }
mspy-win = { path = "crates/mspy-win" }
mspy-ui = { path = "crates/mspy-ui" }
gpui = { version = "=0.3.0", default-features = false, features = ["windows-manifest"] }
gpui_platform = { version = "=0.3.0", default-features = false }
raw-window-handle = "=0.6.2"
unicode-segmentation = "=1.14.0"
async-channel = "=2.5.0"
pinyin = { version = "=0.11.0", default-features = false, features = ["plain", "heteronym"] }
serde = { version = "=1.0.230", features = ["derive"] }
serde_json = "=1.0.157"
sha2 = "=0.11.3"

[workspace.dependencies.windows]
version = "=0.62.2"
features = [
    "Win32_Foundation", "Win32_Graphics_Dwm", "Win32_Graphics_Gdi",
    "Win32_Security", "Win32_Storage_FileSystem", "Win32_System_Com",
    "Win32_System_Diagnostics_ToolHelp", "Win32_System_LibraryLoader",
    "Win32_System_Registry", "Win32_System_RemoteDesktop", "Win32_System_Threading",
    "Win32_UI_Accessibility", "Win32_UI_Input_KeyboardAndMouse",
    "Win32_UI_Shell", "Win32_UI_Shell_Common", "Win32_UI_WindowsAndMessaging",
    "UI_ViewManagement"
]

[profile.release]
opt-level = "z"
lto = "fat"
codegen-units = 1
strip = true
panic = "abort"
debug = 0
incremental = false
```

For portable release builds place the following in the **future** root `.cargo/config.toml`. Use explicit `--target x86_64-pc-windows-msvc` in CI so host build scripts and proc macros keep their host settings. Verify [CRT linkage](https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes) with `dumpbin /dependents`, test on a clean Win11 VM without VC redistributables and check for native components that override CRT selection. The app uses `#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]` with a native fatal-error dialog for release startup failures.

```toml
[target.x86_64-pc-windows-msvc]
rustflags = ["-C", "target-feature=+crt-static"]
```

### Dependency budget

Versions above reflect stable registry answers on the inspection date. Recheck before upgrades. Pin the GPUI family together.

* Use [windows 0.62.2](https://crates.io/crates/windows/0.62.2), the latest 0.62 release and the version in the published GPUI Windows lockfile. [windows](https://crates.io/api/v1/crates/windows) and [windows-sys](https://crates.io/api/v1/crates/windows-sys) both list 0.101.0 as latest stable. Choosing 0.62.2 shares the existing COM, WinRT and Win32 projection with GPUI. Separate windows-sys bindings add manual COM work for the dialogs. The feature list covers our own calls even when building mspy-win independently. Cargo unifies additional features requested by GPUI.
* Use direct GPUI controls. [gpui-component 1.2.0](https://crates.io/crates/gpui-component/1.2.0) defaults to `gpui-pre` pointing at GPUI =0.3.0. It offers valuable editors and widgets but its normalized manifest lists 31 required general dependencies including gpui-base, gpui-kit-assets, ropey, lsp-types, markdown, notify and rust-i18n. Optional speech and syntax features are separate. GPUI already brings image codecs, SVG, ICU segmentation and regex. Building only the controls we use avoids another broad layer. Link-time elimination makes any exact savings uncertain. The cost of this choice is implementing and testing accessible, IME-aware text fields.
* [serde](https://crates.io/api/v1/crates/serde) with derive and [serde_json](https://crates.io/api/v1/crates/serde_json) already occur in GPUI's graph. Use versioned small metadata documents and streaming readers/writers. [sha2](https://crates.io/api/v1/crates/sha2) supplies snapshot and payload integrity digests. [async-channel](https://crates.io/api/v1/crates/async-channel) wakes GPUI from blocking threads. Use [raw-window-handle](https://crates.io/api/v1/crates/raw-window-handle) for a borrowed HWND and [unicode-segmentation](https://crates.io/api/v1/crates/unicode-segmentation) for grapheme editing. No extra runtime, tray kit, SQLite, assets bundle or general-purpose YAML parser.
* [pinyin 0.11.0](https://crates.io/crates/pinyin/0.11.0) has no normal dependencies. `ToPinyin` offers one reading per character. `ToPinyinMulti` plus `.plain()` gives alternatives, with no automatic phrase disambiguation. Replaying the published build script's block grouping on its 41,923 data rows gives 100,217 slots. At x64 widths, the primary u16 array plus 1,550 string slices is about 220 KiB. Heteronyms add a second array, 3,236 slices and 6,077 u16 values, about 258 KiB more. Budget roughly **0.5 MiB** for tables before code, strings and relocation overhead. A hand-built U+4E00–9FFF u16 first-reading table costs 42 KiB plus syllables but sacrifices extension characters and alternate readings, adds data licensing and maintenance. Keep heteronyms unless measurements force a cut. Preserve notices for redistributed code and data.


## 2. Ownership and integration sequence

| Owner | Modules under its own `src/` | Direct dependencies inherited with `workspace = true` |
|---|---|---|
| `mspy-core` | `lib.rs` re-exports the boundary below, `api.rs`, `engine.rs`, `codec/{mod,udp,udl,pinned,deleted,ih}.rs`, `import/{mod,scel,rime,txt,dat}.rs`, `annotate.rs`, `packs.rs`, `merge.rs`, `search.rs`, `store.rs`, `snapshot.rs` | serde, serde_json, sha2, pinyin. Platform-independent std, filesystem paths supplied by caller. Forbid unsafe. |
| `mspy-win` | `lib.rs`, `discovery.rs`, `registry.rs`, `apply.rs`, `reload.rs`, `appearance.rs`, `dialogs.rs`, `instance.rs`, `events.rs`, `tray.rs` | mspy-core, async-channel, raw-window-handle, windows under `[target.'cfg(windows)'.dependencies]`. Keep native calls and unsafe blocks here. |
| `mspy-ui` | `lib.rs`, `driver.rs`, `theme.rs`, `chrome.rs`, `shell.rs`, `components/{field,list,button,drawer,...}`, `views/{phrases,packs,import,candidates,snapshots,settings,quick_add}.rs` | mspy-core, mspy-win, gpui, gpui_platform, async-channel, raw-window-handle, unicode-segmentation. No live path discovery or direct file writes. |
| `mspy-app` | `main.rs`, `args.rs`, binary target `[[bin]] name = "mspy"` at `src/main.rs` | mspy-core, mspy-win, mspy-ui. Parse `std::env::args_os`, acquire primary or forward, start UI, report fatal errors. |

The scaffold owner alone edits root files, member manifests, public boundary stubs and the initial lockfile before handoff. Create compile-ready types and method stubs returning `ErrorKind::Unsupported` for unimplemented operations. Each subsequent owner replaces their own stubs and keeps public exports stable. Core and Win can develop against an in-memory `LiveIme` or temporary fixture directory. UI can start with an empty view and scripted replies. The protocol report is authoritative for file names, offsets, limits, normalization and reload evidence. Logical fields below never specify a byte layout.

## 3. Public Rust contract

All names in the following three blocks are at the corresponding crate root. Signatures with `;` outside traits specify declarations to implement. Opaque structs have private fields. During scaffolding give Engine an actual `Box<dyn LiveIme>` field and assert `Send` on the real implementation. Use the same names, ownership and error channel across crates. No native pointer, GPUI entity or borrowed buffer crosses the data worker boundary.

### mspy_core

```rust
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Io, BadFormat, Unsupported, Invalid, Conflict, Changed, Busy, Denied,
    RecoveryRequired, Platform,
}
#[derive(Clone, Debug)]
pub struct Error { pub kind: ErrorKind, pub message: String, pub os_code: Option<u32> }
// Also implement Display + std::error::Error, and From<std::io::Error>.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot { Udp, Udl, Pinned, Deleted, History }
pub type Bytes = Arc<[u8]>;
pub type Image = BTreeMap<Slot, Option<Bytes>>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reload { Observed, Pending, Unavailable }
#[derive(Clone, Debug)]
pub struct CommitReport { pub reload: Reload, pub warning: Option<String> }
pub trait LiveIme: Send + 'static {
    fn read(&mut self) -> Result<Image>;
    fn commit(&mut self, expected: &Image, changes: &Image) -> Result<CommitReport>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PackId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SnapshotId(pub u64);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrase { pub code: String, pub text: String, pub rank: u16 }
#[derive(Clone, Debug)]
pub struct PhraseRow { pub id: RowId, pub phrase: Phrase, pub conflict: bool }
#[derive(Clone, Debug)]
pub struct Word {
    pub text: String, pub syllables: Vec<String>, pub weight: Option<u32>,
}
#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: RowId, pub slot: Slot, pub text: String,
    pub code: Option<String>, pub rank: Option<u16>,
}
#[derive(Clone, Debug)]
pub struct Pack {
    pub id: PackId, pub name: String, pub enabled: bool,
    pub revision: u64, pub words: usize, pub contributed: usize,
}
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub id: SnapshotId, pub unix_ms: u64, pub label: String,
    pub slots: Vec<Slot>, pub bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme { System, Light, Dark }
#[derive(Clone, Debug)]
pub struct Settings {
    pub theme: Theme, pub backdrop: bool, pub tray: bool,
    pub quick_add_hotkey: bool, pub keep_snapshots: u16,
}
#[derive(Clone, Debug)]
pub struct Capability { pub readable: bool, pub writable: bool, pub reason: Option<String> }
#[derive(Clone, Debug)]
pub struct ViewData {
    pub revision: u64, pub dirty: Vec<Slot>, pub packs_dirty: bool,
    pub capabilities: BTreeMap<Slot, Capability>,
    pub phrases: Arc<[PhraseRow]>, pub packs: Arc<[Pack]>,
    pub candidates: Arc<[Candidate]>, pub snapshots: Arc<[Snapshot]>,
    pub history_bytes: Option<u64>, pub settings: Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format { Auto, MsDat, Scel, Rime, Text, SogouText }
#[derive(Clone, Debug)]
pub enum Target { Phrases, NewPack(String), UpdatePack(PackId) }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictPolicy { Reject, KeepExisting, Replace }
#[derive(Clone, Debug)]
pub struct ImportRequest { pub path: PathBuf, pub format: Format, pub target: Target }
#[derive(Clone, Debug)]
pub struct Preview {
    pub token: u64, pub accepted: usize, pub duplicates: usize, pub conflicts: usize,
    pub rejected: usize, pub ambiguous: usize, pub sample: Vec<String>,
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug)]
pub enum Command {
    Load, Discard,
    PutPhrase { id: Option<RowId>, value: Phrase },
    DeletePhrases(Vec<RowId>), QuickAdd(Phrase),
    PreviewImport(ImportRequest),
    AcceptImport { token: u64, policy: ConflictPolicy, allow_ambiguous: bool },
    CancelImport(u64),
    ExportPhrases { path: PathBuf, format: Format, selection: Option<Vec<RowId>> },
    EnablePack { id: PackId, enabled: bool }, UninstallPack(PackId),
    BrowsePack(PackId),
    RemoveCandidates(Vec<RowId>), Pin(Candidate), Block(Candidate),
    ClearHistory, SaveSettings(Settings),
    TakeSnapshot(String), Restore(SnapshotId), Apply,
}
#[derive(Clone, Debug)]
pub enum Detail {
    None, Preview(Preview), Words { pack: PackId, rows: Arc<[Word]> },
    Exported(usize), Saved(SnapshotId),
    Applied { backup: SnapshotId, report: CommitReport },
}
#[derive(Clone, Debug)]
pub struct Reply { pub view: Arc<ViewData>, pub detail: Detail, pub warnings: Vec<String> }

pub struct Engine { /* private fields, must implement Send */ }
impl Engine {
    pub fn new(root: PathBuf, ime: Box<dyn LiveIme>) -> Self;
    pub fn execute(&mut self, revision: u64, cmd: Command) -> Result<Reply>;
}
pub fn filter_phrases(rows: &[PhraseRow], query: &str) -> Vec<usize>;
pub fn filter_words(rows: &[Word], query: &str) -> Vec<usize>;
```

**Semantics to share across workers**

* `Engine::new` only stores arguments. Move it to one blocking worker. First call `execute(0, Command::Load)`. Later commands carry the last observed `view.revision`. Reject stale mutations with `Changed`, including stale preview tokens. Monotone revisions identify state changes. Dirty means `!view.dirty.is_empty() || view.packs_dirty`, including metadata-only edits. Preview tokens bind parsed content and base revision. Free on cancel, accept or invalidation. Load refuses to discard staged changes. Discard explicitly rereads live state and committed pack membership. Serialize mutations, publish a fresh immutable view only after success and reuse unchanged Arc slices.
* A complete `read` covers all five slots. `None` means verified absence, an access/sharing failure is an error. Unrecognized bytes remain present, round-trippable and read-only. `changes` is sparse, omitted slots stay untouched, `None` requests restoration of verified absence. The engine supplies full expected preimages. Only the adapter knows real paths. Compare before replacement and reject changed files. See §5 for recovery. Never deserialize a path or a capability from a backup as authorization to write.
* IDs are opaque. Reserve zero for drafts. Row IDs survive sorting/filtering and remain unique across both candidate lists. Resolve against the same revision. Rank is one-based display order, validated against the codec. Phrase conflict keys are canonical code plus rank, identical records deduplicate. `PutPhrase { id: None, value }` creates a row. Pass `Some(id)` to edit. Manual edits and accepted imports stage changes. `QuickAdd` validates, stages and applies only its own UDP change in one worker operation on clean state. If dirty, offer to resolve pending changes first. Preserve overlay text on failure.
* `Pin` and `Block` take an existing row or a new draft with `RowId(0)`. Validate source ID and target representability. Removing a deleted row unblocks it. Do not infer unsupported wire fields. ClearHistory is an explicit confirmed staged action. Restore requires clean state, a confirmation summary and a fresh pre-restore snapshot. Settings persist independently. Defaults are System, backdrop enabled, tray off, shortcut enabled, retain 20 automatic snapshots. Keep manual snapshots until explicitly removed by the user.
* Search returns source indices in stable order. Empty query uses identity mapping without allocation in UI. For edits, trim codes and normalize ASCII case according to the protocol. Keep phrase text intact. Do not silently replace an existing conflict. `Replace` applies to explicitly reviewed UDP conflicts only. Pack policy always protects self-learned data.

### mspy_win

```rust
use std::path::PathBuf;
use mspy_core::{LiveIme, Result};
use raw_window_handle::WindowHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch { Main, QuickAdd, Tray }
#[derive(Clone, Debug)]
pub enum DesktopEvent { Open(Launch), AppearanceChanged, Quit, Warning(String) }
#[derive(Clone, Copy, Debug)]
pub struct Appearance {
    pub dark: bool, pub high_contrast: bool, pub transparency: bool,
    pub accent_rgb: Option<u32>, pub system_colors: Option<SystemColors>,
}
#[derive(Clone, Copy, Debug)]
pub struct SystemColors {
    pub window: u32, pub text: u32, pub highlight: u32, pub highlight_text: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop { Solid, Mica, Acrylic }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog { ImportPhrases, ImportPack, ExportDat, ExportText, ExportSogou, ExportRime }

pub struct Desktop { /* private, kept on main thread */ }
impl Desktop {
    pub fn acquire(launch: Launch) -> Result<Option<Self>>;
    pub fn events(&self) -> async_channel::Receiver<DesktopEvent>;
    pub fn configure(&self, tray: bool, quick_add_hotkey: bool) -> Result<()>;
}
pub fn data_root() -> Result<PathBuf>;
pub fn discover() -> Result<Box<dyn LiveIme>>;
pub fn appearance() -> Result<Appearance>;
pub fn decorate(owner: WindowHandle<'_>, dark: bool, material: Backdrop) -> Result<Backdrop>;
pub fn choose_file(owner: WindowHandle<'_>, dialog: Dialog) -> Result<Option<PathBuf>>;
pub fn show_error(message: &str);
```

* `acquire` holds a named `Local\MSPY.Manager.<user-SID>` mutex handle for the session. Use `CreateMutexW` without initial ownership and check `ERROR_ALREADY_EXISTS` immediately. Use the same user-scoped name for the hidden top-level window class. Forward only known fixed launch values to that window with a registered message, a bounded startup retry and acknowledgement. Return `Ok(None)` only after handoff. Never accept paths, pointers, edit commands or arbitrary IPC payloads. A per-profile writer lock also protects concurrent sessions.
* The primary starts a hidden, unshown, top-level Win32 window on a dedicated message-pump thread. It receives registered handoff, shell restart and settings broadcasts. Single consumer `events()` integrates via async receive. No polling. Handle [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey) with `MOD_ALT | MOD_SHIFT | MOD_NOREPEAT`, VK P, and WM_HOTKEY. Report collisions and retain manual Quick Add. Idempotent `configure` sends controls to the owner thread, rolls back partial changes and reports errors. Optional [Shell_NotifyIconW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw) adds an embedded icon and version, opens main/Quick Add/Exit, recreates it after TaskbarCreated. Drop unregisters hotkey, removes icon, releases owned HICON, closes pump, joins thread and releases guard in that order. Keep WndProc panic-free.
* `data_root` resolves the current user's LocalAppData via `SHGetKnownFolderPath`, appends `MSPYManager`. `discover` resolves the IME independently via known folders, verified HKCU layout and protocol-specific names. Never create an empty IME tree to paper over an unsupported installation. Defer expensive reads to `Load`. `appearance` reads HKCU `Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` DWORDs `AppsUseLightTheme` (0 dark) and `EnableTransparency`, with system fallback. Query `UISettings::GetColorValue(UIColorType::Accent)`, `SPI_GETHIGHCONTRAST` and `GetSysColor`. Convert COLORREF BGR to 0xRRGGBB. Re-evaluate on setting, theme and color changes.
* Borrow via `raw_window_handle::HasWindowHandle::window_handle(&*window)`. GPUI has a similarly named inherent method returning its **own** handle. Match `RawWindowHandle::Win32`, convert `hwnd.get()` only inside mspy-win and never retain the native handle beyond its borrow. On the GPUI foreground thread the Windows platform has initialized OLE. Invoke COM dialogs there, after deferring out of render/update borrows. Use `CoCreateInstance` for `IFileOpenDialog` or `IFileSaveDialog`, `FOS_FORCEFILESYSTEM`, type filters, owner HWND and overwrite prompt. User cancellation returns `Ok(None)`. Free returned PWSTRs via `CoTaskMemFree`, keep paths as OsString. Don't move apartment-bound COM objects to the engine.
* `Win32_UI_Shell_Common` gates COMDLG_FILTERSPEC. `Win32_Graphics_Gdi` gates WNDCLASSW. `Win32_Security` gates CreateMutexW and supports SID checks. `Win32_System_Diagnostics_ToolHelp`, `Win32_System_Threading` and `Win32_System_RemoteDesktop` cover process snapshots, token/path inspection, optional termination and session verification. See the [generated 0.62.2 bindings](https://docs.rs/crate/windows/0.62.2/source/src/Windows/Win32/).

### mspy_ui and entry point

```rust
pub fn run(
    engine: mspy_core::Engine,
    desktop: mspy_win::Desktop,
    launch: mspy_win::Launch,
) -> mspy_core::Result<()>;
```

The app calls `Desktop::acquire(launch)?` first. Forwarded invocations exit immediately. Primary calls `Engine::new(mspy_win::data_root()?, mspy_win::discover()?)`, then `mspy_ui::run(engine, desktop, launch)`. Handle startup errors via `mspy_win::show_error` and nonzero exit. No args opens main, `--quick-add` opens or focuses one overlay, `--tray` keeps one process resident with no initial window. Reject contradictory or unknown flags. A forwarded tray request enables tray for this session. On tray registration failure, reveal main.

UI owns `Desktop` for the event-loop lifetime. Set `QuitMode::Explicit` for resident tray operation, otherwise `QuitMode::LastWindowClosed`. Avoid closing the only window while another open task is pending. On exit resolve dirty state, await any commit, shut down the engine thread, then release the desktop guard. On application-level task failure, surface it even when there is no window.

## 4. Verified GPUI 0.3.0 surface

The published [application factory](https://docs.rs/gpui_platform/0.3.0/gpui_platform/fn.application.html) calls `Application::with_platform(current_platform(false))`. Older examples using `Application::new()`, `Model<T>`, `View<T>`, or synchronous `open_window(...).unwrap()` will break this integration. Use `Entity<T>` from `cx.new`, `Context<T>` and `Render`. A minimal window based on the [published example](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui/examples/hello_world.rs) follows.

```rust
use gpui::{prelude::*, App, Bounds, Window, WindowBounds, WindowOptions,
           WindowBackgroundAppearance, div, px, size};

struct Shell;
impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child("自定义短语")
    }
}
fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1040.), px(720.)), cx);
        cx.open_window(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_background: WindowBackgroundAppearance::MicaBackdrop,
            ..Default::default()
        }, |_, cx| cx.new(|_| Shell)).detach_and_log_err(cx);
        cx.activate(true);
    });
}
```

* [App::open_window](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui/src/app.rs#L1768) takes a `'static FnOnce(&mut Window, &mut App) -> Entity<V>`, with `V: Render + 'static`, and returns `Task<anyhow::Result<WindowHandle<V>>>`. The example detaches via `TaskExt` in the prelude. Production awaits in `cx.spawn(async move |cx: &mut gpui::AsyncApp| { ... })`, stores typed window handles on success and reports failures. Keep tasks/subscriptions alive or deliberately detach. `cx.notify()` after state changes. Use weak entity references in long-lived subscriptions and tolerate closed windows.
* [WindowOptions](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui/src/platform.rs#L2829) includes `window_min_size`, `titlebar`, `kind`, `focus`, `show`, `is_resizable` and `window_background`. Use `WindowKind::Normal` for main and `WindowKind::PopUp` for the independent overlay. Use `TitlebarOptions { appears_transparent: true, ..Default::default() }` with a custom bar. Mark separate regions via `.window_control_area(WindowControlArea::Drag)`, `Min`, `Max`, `Close`. Keep search, buttons and editor out of drag areas. Test maximize hover/Snap Layouts, double-click, system menu and DPI transitions. Retain the native title bar if these fail.
* GPUI Windows maps `MicaBackdrop` and `MicaAltBackdrop` to DWM 2 and 4. The backend silently skips unsupported builds. Use GPUI Mica for main and have `decorate` verify the result with DwmGetWindowAttribute, set [immersive dark mode](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute), and return the actual material. For Quick Add request a transparent GPUI background and DwmSetWindowAttribute with `DWMWA_SYSTEMBACKDROP_TYPE` / `DWMSBT_TRANSIENTWINDOW` (3). [Documented system backdrops](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwm_systembackdrop_type) require Windows 11 build 22621+. Avoid painting opaque fill over a working material. On rejection, disabled effects, high contrast or a composition issue, explicitly clear the material where supported, set `WindowBackgroundAppearance::Opaque` and paint the solid surface. Retain `cx.observe_window_appearance(window, ...)` subscription.
* Text fields must support Chinese IME composition. Adapt [examples/input.rs](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui/examples/input.rs) with `EntityInputHandler`, `FocusHandle`, `ElementInputHandler::new(bounds, entity)` and `window.handle_input` during paint. Convert UTF-16 ranges to UTF-8 byte boundaries safely, preserve marked text, selection, graphemes, clipboard and candidate positioning. An active composition receives Enter and Esc first.

## 5. Data flow, recovery and privacy

### Import and export

Use bounded `BufRead` and a checked byte cursor with `checked_add`, `get(range)`, `u16::from_le_bytes` and strict UTF-16 decoding. Reject impossible lengths before reserving memory. Initial budgets are 128 MiB per external file, 1 MiB per text line, one million decoded entries, 32 preview rows and 50 warning samples with aggregate counts. Fail visibly on excess. These are product limits independent of stricter wire limits. No normal path needs a new regex, YAML or legacy encoding dependency.

| Input | Parser and output policy |
|---|---|
| Microsoft .dat | Detect verified signatures and versions, then route to the corresponding UDP or UDL codec. Reject target mismatch. Retain opaque bytes, unknown records, metadata and ordering. Test unchanged byte-for-byte round trips before enabling writes. Export a selected UDP set only with a verified standalone writer. No extension-only inference. |
| Sogou .scel | Pack input. Support fixture-verified variants using their header, pinyin index table, grouped homophones and length-prefixed UTF-16LE entries. Validate every index, count, extension boundary and string alignment. Skip known extension payloads by declared length. Reject unknown variants. Prefer supplied syllables. |
| [Sogou phrases](https://pinyin.sogou.com/help.php?list=1&q=9) and TXT | Support single-line `code,rank=phrase` and `code=phrase`. Split on the first equals sign and keep value whitespace. TXT defaults missing rank to 1 and reports conflicts. Support word-only lines for packs. Detect UTF-8 with/without BOM and BOM-marked UTF-16. Reject invalid encodings, multiline macros and unrepresentable records with a diagnostic. Never execute templates. |
| [Rime .dict.yaml and custom phrase tables](https://github.com/rime/home/wiki/UserGuide) | Skip a bounded header through standalone `...` if present. Accept the conventional tab-separated text, optional space-delimited code and optional numeric weight. Handle declared simple column order or report unsupported schema. Accept headerless phrase TSV. Ignore comments and blank lines. Flag [import_tables](https://github.com/rime/home/wiki/DictionaryPack) as unresolved, never traverse files. No YAML tags, aliases or includes. Map weight to deterministic relative priority, disclose any loss of rank information. |

Export UTF-8 TXT (`Text`), Sogou ranked TXT (`SogouText`) and Rime phrase TSV (`Rime`) via distinct dialog choices, with loss warnings before flattening rank or syllable boundaries. Standard TXT omits rank, ranked TXT preserves it. Reject embedded line breaks, invalid delimiters and incompatible target shapes. Never allow an export destination to alias live files or internal storage. Write via a sibling temp file after the user's overwrite decision.

**Offline annotation.** Preserve valid supplied syllables. Next apply a small longest-match phrase override list (for example 重庆 → chong qing and 银行 → yin hang), then use character readings. Normalize tone-free syllables and map ü to the verified codec spelling at the boundary. Deduplicate readings that differ only by tone. Flag unresolved polyphones in preview, accept the first reading only on explicit opt-in, reject unknown glyphs unless a valid code was provided. Do not generate a Cartesian product or silently drop characters.

### Reversible pack ownership

1. Store `settings.json`, `manifest.json`, immutable `packs/<id>/<revision>.jsonl`, per-generation ownership data, `snapshots/<id>/` and `pending.json` below the private local data root. Schema-version every document, reject newer unknown schemas before writes. Use internal numeric IDs for file names and keep display names separate. Save through unique sibling files, flush and sync, then replace. No cloud sync, telemetry or raw phrase/history text in diagnostics.
2. Key UDL records by exact text plus canonical syllable sequence, with identity adjustments only where protocol evidence requires. Preserve existing order and self-learned weights. Retain per-key originating pack IDs, whether a user record predated import, and the last emitted record fingerprint including relevant learning metadata. Store provenance in the sidecar. Deterministically order new keys by stable pack ID then source order. Keep cross-pack duplicates once.
3. Before each apply, reconcile the most recent live bytes with the last generation. An unowned or externally edited record is user-owned. Delete only an unchanged manager-inserted record with zero active owners. Track external deletion as a suppression to avoid silently resurrecting words. If a user learns an identical word without a detectable byte change, ownership is intrinsically ambiguous. Preserve uncertain records, show a count and offer review. Fail closed when provenance is missing or incompatible.
4. Pack update uses a new immutable revision under the same ID. Toggle, update and uninstall recompute the desired union against current data. Retain payloads referenced by any snapshot. Browse one pack on demand and release decoded words when leaving it. A membership-only change may have zero live byte changes. Commit its manifest and ownership generation together and omit IME restart.

### One-click apply, restore and failure boundaries

1. Core validates only supported writable slots, checks the base revision, re-reads and compares against the staged preimage. On external edits return `Changed` and let the user review a refreshed merge. No silent last-writer-wins. Skip empty applies. Build candidate bytes in memory and decode them again before touching the live directory.
2. Create a durable verified snapshot of affected slots including absence markers, size, SHA-256, timestamp, schema, applicable pack revision references and ownership generation. Store immutable byte payloads with a manifest written last. Manual snapshots capture all readable slots. History is sensitive. Confirm that cleanup leaves a recoverable copy and show its retention. Snapshot failure aborts the operation. Write a synced `pending.json` journal with snapshot ID, expected and desired digests, old and staged manifest generations.
3. Win takes the profile write lock and checks current-user roots, fixed allowed slot paths, reparse points, sharing and preimages again. Quiesce only with a protocol-verified method when required. Re-check after quiescence. Write same-volume sibling temps with exclusive creation and `sync_all`. For an existing file use [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew) with backup and normal ACL preservation. Its WRITE_THROUGH flag is unsupported. For verified absence use a no-overwrite rename. For restoring absence move the old file to a reversible backup first. Detect races, re-read and verify each result. There is no atomic transaction across the set of files or unconditional exclusion of external writers.
4. On partial failure inspect actual disk state, compensate only where current bytes still match this operation's output. Preserve unexpected data and surface `RecoveryRequired` for any uncertain state. Before the next write, recover the journal. All-old means discard staged generation, all-new means complete manifest publication, mixed means verified compensation or explicit recovery. Retain the affected snapshot and journal until resolved. Handle membership-only operations by comparing manifest generation. Never depend on destructors after panic or power loss.
5. After verified writes the adapter attempts the least disruptive evidenced refresh. Report `Observed` only on an actual activation signal, `Pending` when saved but awaiting IME restart, `Unavailable` for unsupported refresh. A reload failure after a successful write returns `Ok(CommitReport)` with a warning. No unconditional termination. Any future forced restart path needs separate explicit consent, exact process identity/path, same SID and session, minimum access rights and bounded wait. Never kill generic text services by name. Recheck files for late IME overwrites.
6. Core publishes the matching manifest and provenance, clears journal, then prunes unreferenced old automatic backups. A publication failure after live changes blocks further writes pending recovery. Restore verifies hashes and schema, previews touched slots and user changes since backup, captures current state and follows the same commit path. Require explicit consent before overwriting newer learned data. Never use backup-provided absolute paths.

## 6. Fluent design system

These are project tokens inspired by Windows 11, defined in GPUI logical pixels. Values use **#RRGGBB** or **#RRGGBBAA**, suitable for `rgb` or `rgba`. Alpha layers composite over the current material or solid fallback. Avoid nested translucent cards.

| Token | Light | Dark |
|---|---|---|
| Solid window | #F3F3F3 | #202020 |
| Material tint | #FFFFFF26 | #20202033 |
| Content surface | #FFFFFF80 | #FFFFFF0D |
| Card / elevated flyout | #FFFFFFB3 / #FCFCFC | #FFFFFF0F / #2C2C2C |
| Control / hover / pressed | #FFFFFFB3 / #00000009 / #00000010 | #FFFFFF0F / #FFFFFF15 / #FFFFFF1F |
| Card stroke / divider | #0000000F / #00000014 | #FFFFFF12 / #FFFFFF17 |
| Primary / secondary / disabled text | #1A1A1A / #5C5C5C / #949494 | #FFFFFF / #C8C8C8 / #868686 |
| Accent / on accent | #005FB8 / #FFFFFF | #60CDFF / #000000 |
| Selected fill / focus | #005FB81A / #005FB8 | #60CDFF24 / #60CDFF |
| Success / warning / error | #0F6C38 / #8A4B08 / #B10E1C | #6CCB5F / #FCE100 / #FF99A4 |

Use the system accent when readable, choosing a darker variant against light surfaces or a lighter one against dark surfaces. Compare black and white foreground contrast, require 4.5:1 for body text and 3:1 for focus indicators. Fall back to the table if necessary. Give status badges an icon and label. High contrast overrides custom colors with system window, text, highlight and highlight text and disables translucency.

[Windows typography](https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/typography) via DirectWrite uses Segoe UI Variable, Segoe UI fallback, Microsoft YaHei UI for Chinese runs and system fallback for missing glyphs. Verify installed families, mixed Han/Latin baselines and IME marked text. Never package system fonts. Caption 12/16 regular, body 14/20 regular, emphasized body 14/20 semibold, section 20/28 semibold, page 28/36 semibold. Use 4, 8, 12, 16, 24, 32 spacing. Controls radius 4, cards and flyouts 8, stroke 1, visible focus ring 2 with 2 offset. System Segoe Fluent Icons at 16 or 20, accessible names on all actions, tiny geometric fallback paths when missing. Use a small embedded icon resource for EXE and tray. Respect reduced motion, limit transitions to 120–160 ms and avoid idle animation.

### Layout and input

* Main starts at 1040 × 720, minimum 760 × 500. A 40-high title bar sits over a 216-wide NavigationView sidebar. Collapse to a 56 rail below 900 width with tooltips and accessible names. Mark selected navigation with a 3 × 16 accent strip. Use 24 page padding, 32-high controls, 40-high rows and a sticky command bar with dirty count and apply status.
* **自定义短语** has search, New, Import, Export, Apply and a virtual list with code, text, rank, conflict and overflow actions. Open a 360-wide edit drawer, overlaying on narrow windows. Show validation inline and retain selections by ID. **词库** uses compact pack cards with enable toggle, ownership counts, Update and Uninstall. The wizard shows file, format, counts, conflicts, ambiguous readings, preview and confirmation. Its word browser uses a second virtual list.
* **候选词** switches between Pinned and Blocked, supporting unpin, unblock and representable pin/block actions. Use `ChsPinyinPinnedCands.dat` and `ChsPinyinDeletedCands.dat` only after protocol verification. Separate input history cleanup with scope, size, confirmation and retention notice. **快照** shows newest first with reason, affected files, timestamp, size and rollback preview. **设置** groups appearance, hotkey, tray, retention and read-only diagnostics.
* **快速添加** is one focused 420 × 252 overlay clamped to the active monitor work area. Focus phrase first, then code, rank and Save and Apply. Use the shared validation and conflict engine. Close only after successful save or deliberate dismissal. Show a pending-reload notice when applicable. Do not silently read the clipboard.

| Gesture | Scope and action |
|---|---|
| Ctrl+K | Focus current search and select the query. |
| Ctrl+N | Start a new custom phrase. Prompt before discarding a draft. |
| Ctrl+S | Validate current editor, stage and apply reviewed pending changes. Overlay runs QuickAdd. |
| Alt+Shift+P | Global while process is running and registration active. Open or refocus overlay. |
| Esc | Cancel composition first, then transient menu, drawer, overlay or search in that order. Confirm dirty dismissal. |
| Tab / Shift+Tab, arrows, Enter, Space | Traverse named controls, move list selection, open selected editor or toggle focused control. Keep focus in modal surfaces and restore it to the invoking element. |

### Responsiveness and release gates

* [uniform_list](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui/src/elements/uniform_list.rs#L22) takes `(id: impl Into<ElementId>, item_count: usize, f: impl 'static + Fn(Range<usize>, &mut Window, &mut App) -> Vec<R>) -> UniformList` for `R: IntoElement`. Use a bounded height with hidden overflow on the parent. Keep every row exactly 40 high including stroke, ellipsize long text, and put all variable-height detail in the drawer. GPUI measures one item. Render only the requested range using Arc-backed records and a filtered index vector. Track a persistent `UniformListScrollHandle` with `.track_scroll(&handle)`, reset or clamp on query change.
* Open the shell before heavy IO. A bounded command channel feeds `Engine::execute` on one dedicated thread using blocking receive. Use a foreground GPUI task awaiting the result/event channels to update a shared entity. Never block the UI on a channel send or join during normal interaction. Dispatch search separately on immutable snapshots using a latest-query queue, a short 30–50 ms debounce for large sets, precomputed normalized keys and a (revision, query generation) guard. Drop obsolete results. Release inactive large pack views. Never parse, sort, clone 100k records or read the registry per frame.
* Measure frame delivery with 100k mixed Han/Latin records while searching and importing. At 60 Hz the budget is 16.67 ms, at 120 Hz 8.33 ms. Report p50/p95 frame times, dropped frames, keystroke-to-results and data size. Aim for p95 search under 100 ms on the reference PC. Measure launch to first frame and first usable data separately, private bytes and working set after 60 seconds idle, CPU wakeups and tray-only memory. Include GPU/driver, display scaling, refresh rate, cold versus warm caches and sample count. Zero timer-driven redraws at rest.
* Test strict decode on truncated and unknown files, no-op binary equality, duplicate/collision resolution, polyphones, odd UTF-16, >100k records, multi-owner pack removal, update after new self-learning, manifest-only changes, concurrent edits, access denied, mid-commit failure, crash recovery, missing-file rollback and malformed snapshots. Use synthetic or explicitly authorized fixtures. Run manual UI tests for Chinese composition, supplementary characters, high contrast, Narrator, 100/150/200% DPI, tray restart, shortcut collisions and multiple launches. Never run destructive tests against the real profile.
* Build a minimal GPUI window first, then the full app with the same profile. Compare actual PE sizes against 8–15 MB, inspect dependency duplicates, PE imports, resources and cold start. If over target measure feature and section costs before changing anything, compare `opt-level = "s"` and `"z"` against scroll/merge timings and remove unused codecs/assets where upstream features permit. Avoid executable packers. Never promise the size goal without a measured artifact.

**Checks performed on this document.** The two TOML snippets parsed successfully. Feature names and version pins for gpui, gpui_platform, windows and pinyin matched their published manifests. Rust 1.101.0 accepted a metadata-only harness with the three API blocks, placeholder bodies, stand-ins for external handle/channel types and Send checks for the command and reply types. The GPUI example was checked against source only. Real workspace dependency resolution, GPUI linking, IME behavior and all performance targets still need verification.

After scaffolding and generating the lockfile, run from x64 Developer PowerShell.

```powershell
cargo test --locked -p mspy-core
cargo check --workspace --locked --target x86_64-pc-windows-msvc
cargo test --workspace --locked --target x86_64-pc-windows-msvc
cargo tree -d --locked --target x86_64-pc-windows-msvc
cargo tree -e features -i gpui --locked --target x86_64-pc-windows-msvc
cargo build --release --locked --target x86_64-pc-windows-msvc -p mspy-app --bin mspy
$exe = 'target\x86_64-pc-windows-msvc\release\mspy.exe'
(Get-Item -LiteralPath $exe).Length
dumpbin /dependents $exe
dumpbin /headers $exe
```
