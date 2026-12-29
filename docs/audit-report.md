# Microsoft Pinyin Manager · Independent release audit

**Verdict — block live dictionary writes until the five P0 findings are resolved.** The project can keep its four-crate structure. It needs one transaction owner for the entire profile and explicit lifecycle management for native dialogs and text composition.

| Priority | Findings | Release decision |
| --- | --- | --- |
| P0 · Critical | 1–5 | Gate live writes and restore. Resolve the native dialog crash path before shipping import or export. |
| P1 · High | 6–13 | Address data integrity, availability and Windows lifecycle issues before broad deployment. |
| P2 · Follow-up | 14–17 | Correct UI state, interoperability and Windows integration details. |

**Scope and evidence.** This audit covers the 2026-12-29 working tree at `D:\projects\ms`, including untracked source, against [architecture.md](architecture.md) and [mspy-protocol.md](mspy-protocol.md). Repository paths below are relative to that root. Dependency paths are relative to `C:\Users\y\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f`. The review included the pinned GPUI and Windows bindings. Line numbers refer to the sources reviewed.

**Verification limits.** These are static source traces. The reproduction steps describe tests to run on synthetic fixtures or an isolated Windows desktop. No build, test, process termination, registry edit or live IME write was performed. Conditional paths are identified explicitly. Measurements attributed to the protocol document came from its earlier isolated experiments.

## P0 · Critical

### 1. A native save can overwrite a committed UDL after verification

**Source.** `crates/mspy-win/src/discovery.rs:41-55`, `crates/mspy-win/src/apply.rs:200-241`, `crates/mspy-win/src/apply.rs:252-280`, `crates/mspy-win/src/reload.rs:114-132`, `crates/mspy-core/src/merge.rs:31-39`. See `docs/mspy-protocol.md:8-9`, `docs/mspy-protocol.md:182-190` and `docs/mspy-protocol.md:258-268`.

**Reproduction.** In an isolated fixture, let the native owner retain a dirty dictionary A. Enable a pack, publish B, allow the immediate readback to succeed and then let the owner save A. Reload the manager. The manifest can claim the pack is installed while its keys are missing. Reconciliation records missing managed keys as suppressed.

**Impact.** The adapter includes only the primary UDL in its five slots. It never checks the native `ChsPinyinUDL.dat.bak` or pending `ChsPinyinUDL_Setting.dat`. Process inspection happens after publication. A successful file replacement and short readback cannot establish that the running IME will retain the changes. The protocol documents a stale native save in isolation. Its frequency on a real desktop is unknown.

**Fix and verification.** Default to validated export and user-mediated Settings import. Gate experimental offline replacement on verified writer quiescence, a fresh preimage, backup consistency and absence of an unresolved Settings merge. Preserve both native copies for recovery and re-merge after the last native save. When those conditions cannot be established, leave the live UDL untouched. Verify that delayed saves and divergent backups stop publication or trigger explicit reconciliation.

### 2. A second session can erase an active journal or replace an immutable pack revision

**Source.** `crates/mspy-win/src/instance.rs:149-165`, `crates/mspy-win/src/apply.rs:209-220`, `crates/mspy-core/src/engine.rs:46-50`, `crates/mspy-core/src/engine.rs:488-497`, `crates/mspy-core/src/snapshot.rs:187-227`, `crates/mspy-core/src/snapshot.rs:239-291`, `crates/mspy-core/src/packs.rs:100-110`, `crates/mspy-core/src/store.rs:94-109`. See `docs/architecture.md:354-364`.

**Reproduction.** Use two engine instances with a shared fixture root and live image. Pause A after writing `pending.json` at line 267. Let B load before A publishes any file. B sees the old manifest and old bytes and deletes the journal at line 226. Resume A and interrupt it after replacement but before manifest publication. There is now no journal to recover. A separate race occurs when two pack updates choose the same unused revision before either publishes it.

**Impact.** The primary guard is session-local. The profile mutex covers only the adapter call. Recovery, snapshot publication, pack allocation, settings updates and manifest publication happen outside it. Metadata-only transactions skip the adapter call. Creating a unique temporary file protects that file, while the final rename can replace a concurrently published destination.

**Fix and verification.** Acquire a single cross-session profile lease before reading the recovery state. Hold it through generation checks, snapshot creation, journal publication, live edits, manifest publication, journal removal and pruning. Serialize pack allocation and settings updates under the same lease. Publish immutable payloads with no-replace semantics and retry allocation on collision. Confirm that a second writer receives a busy result at every pause point and that a crash leaves one recoverable generation.

### 3. Recovery can forget a displaced external edit

**Source.** `crates/mspy-win/src/apply.rs:441-465`, `crates/mspy-win/src/apply.rs:475-514`, `crates/mspy-core/src/snapshot.rs:173-180`, `crates/mspy-core/src/snapshot.rs:216-226`, `crates/mspy-core/src/snapshot.rs:274-284`. See `docs/architecture.md:364`.

**Reproduction.** Use a single changed slot. After the last preimage comparison, let another writer save unexpected bytes C before `ReplaceFileW` runs. The replacement puts the manager’s desired B at the live path and C in the backup sibling. Backup verification fails. Compensation sees that C differs from the expected A and preserves the sibling. Restart with B still live.

**Impact.** The journal contains expected and desired digests but no sibling identity or unresolved-conflict state. Recovery sees all desired bytes, publishes the staged manifest and removes the journal. The only copy of C can be an untracked GUID-named temporary file. The data is still present, but the supported recovery path has lost its location and the reason to inspect it.

**Fix and verification.** Allocate operation and backup identities before replacement. Persist validated, relative sibling identifiers and per-slot phases in the journal. Record unresolved compensation before returning an error and inspect any displaced data after abrupt interruption. Require reconciliation whenever a sibling contains unexpected bytes, even with an all-old or all-new destination. Inject the race in the compare/replace gap and verify that restart retains both versions and a visible recovery action.

### 4. Restore can discard newer learning without a loss preview

**Source.** `crates/mspy-ui/src/views/snapshots.rs:22-40`, `crates/mspy-ui/src/shell.rs:534-536`, `crates/mspy-ui/src/shell.rs:591-620`, `crates/mspy-core/src/engine.rs:234-277`, `crates/mspy-core/src/engine.rs:523-525`, `crates/mspy-core/src/snapshot.rs:112-130`. See `docs/architecture.md:366`.

**Reproduction.** Capture a manual snapshot, add a learned word to the fixture and reload so the current image is fresh. Select the older snapshot and confirm the generic rollback prompt. The older UDL and ownership replace the newer state. A snapshot recording absence can also remove a file created since capture.

**Impact.** The prompt gives the label, timestamp and slot names. It omits newer learned entries, changed weights, files to be removed and membership changes. A pre-restore backup helps recovery but cannot supply informed consent. Even a Quick Add backup can include UDL when load-time reconciliation changed ownership. See `crates/mspy-core/src/engine.rs:74-78`, `crates/mspy-core/src/engine.rs:302-305` and `crates/mspy-core/src/snapshot.rs:251-253`.

**Fix and verification.** Produce a restore preview bound to snapshot identity, current revision and live fingerprints. Show added, changed and removed records, transitions to absence and pack membership changes. Preserve newer learning by default or require separate explicit consent for its loss. Reject an expired preview and capture the current image before applying. Verify both a newer word and an absent-to-present transition.

### 5. A native file picker can re-enter GPUI while its app is borrowed

**Source.** `crates/mspy-ui/src/views/import.rs:15-22`, `crates/mspy-win/src/dialogs.rs:96-125`, `crates/mspy-ui/src/driver.rs:104-113`, `Cargo.toml:57`. Dependency trace through `gpui-0.3.0/src/window.rs:3268-3272`, `gpui_platform_windows-0.3.0/src/dispatcher.rs:118-129`, `gpui_platform_windows-0.3.0/src/platform.rs:1241-1244`, `gpui_platform_windows-0.3.0/src/platform.rs:1273`, `gpui_platform_windows-0.3.0/src/platform.rs:1373-1376`, `gpui-0.3.0/src/app/async_context.rs:176-179` and `gpui-0.3.0/src/app.rs:160-162`.

**Reproduction.** Open Import or Export from a normal mouse click. Keep the picker open and trigger a registered hotkey or forward a launch from a second invocation. If the native modal loop dispatches the queued foreground task before the picker returns, the listener calls `AsyncApp::update` while the outer update is still active.

**Impact.** `Window::defer` releases the shell entity borrow, then invokes the callback through another window update. The synchronous `IFileDialog::Show` therefore runs inside a GPUI app borrow. Re-entry can reach an unwrapped failed mutable borrow and abort the release process, including unsaved drafts. The code establishes the conditional failure path. Native message timing was not exercised.

**Fix and verification.** Prefer GPUI’s asynchronous file prompts. If custom filters require a separate bridge, model it on `gpui_platform_windows-0.3.0/src/dialog.rs:81-145`, with serialized requests, a dedicated STA, owner-lifetime protection, cancellation and asynchronous return of the chosen path. Recheck the owning window and revision on completion. Exercise hotkeys, forwarded launches, cancellation and owner closure while the picker is active.

## P1 · High

### 6. Readable PIN, DEL and history files become writable without lifecycle validation

**Source.** `crates/mspy-core/src/codec/mod.rs:76-94`, `crates/mspy-core/src/codec/pinned.rs:16-21`, `crates/mspy-core/src/codec/ih.rs:23-28`, `crates/mspy-core/src/engine.rs:195-224`, `crates/mspy-core/src/engine.rs:482-486`, `crates/mspy-ui/src/views/candidates.rs:59-68` and `crates/mspy-ui/src/views/candidates.rs:76-103`. See `docs/mspy-protocol.md:9` and `docs/mspy-protocol.md:223-227`.

**Reproduction.** Load synthetic populated candidate files with the accepted compatibility tuple and a history image with a matching bitmap. The UI enables removal and clearing. Applying the staged change rewrites candidates or replaces history with an empty 5,120-byte image.

**Impact.** The format checks establish readability. The protocol explicitly reserves live edits until native persistence and populated identifiers have been verified. The same capability is shared by restore.

**Fix and verification.** Separate format support from live-write authorization. Keep these live slots read-only in the engine and adapter, including restoration to absence, while retaining fixture encoders. Confirm that all public commands reject live changes until isolated populated-file tests establish safe persistence.

### 7. Unrelated background learning can leave staged changes with no retry path

**Source.** `crates/mspy-core/src/snapshot.rs:239-245`, `crates/mspy-core/src/engine.rs:335-354`, `crates/mspy-ui/src/shell.rs:831-863`. The observed background updates are described at `docs/mspy-protocol.md:28-30`.

**Reproduction.** Stage a UDP phrase. Modify only history in the fixture, then apply. The full five-slot equality check returns `Changed`. Repeating Apply compares the same stale base. Load refuses dirty state and the toolbar offers Discard in place of Refresh.

**Impact.** The conservative preimage check protects writes, but an unrelated history update can leave the user forced to abandon staged work to refresh. Long-running sessions and pack imports are especially exposed.

**Fix and verification.** Keep a full fresh image and track the actual dependencies of the staged operation, including ownership. Rebase independent changes and rebuild the staged plan. For intersecting changes, present a reviewed merge while retaining the draft. Check that an IH-only update survives a UDP apply and that concurrent UDP edits still cause a conflict.

### 8. Retention can discard the newest recovery copy, and old metadata can block loading

**Source.** `crates/mspy-core/src/snapshot.rs:64-75`, `crates/mspy-core/src/snapshot.rs:133-167`, `crates/mspy-core/src/engine.rs:96`, `crates/mspy-core/src/engine.rs:311-320`, `crates/mspy-core/src/engine.rs:427-429` and `crates/mspy-core/src/packs.rs:100-110`.

**Reproduction.** Fill the automatic retention quota using a fixture clock, move the clock backward and apply another change. The freshly captured backup sorts behind the retained copies and can be deleted immediately. Separately, damage one historical snapshot manifest and reload. The error at line 145 aborts the entire list and therefore engine loading. To observe orphaned payloads, stage a pack and discard it, or fail planning after its payload is written.

**Impact.** The returned backup ID may already be unusable. A damaged historical record can prevent access to healthy current data. The existing pruner removes only snapshot-local files. It does **not** delete pack payloads referenced by older snapshots. The current storage issue is accumulation of abandoned or superseded pack revisions.

**Fix and verification.** Always protect the backup just created and any pending-journal reference. Order retention by a durable monotonic sequence. Isolate broken historical entries with a warning, while keeping a broken active recovery record blocking. Reclaim payloads only after tracing committed, staged, journal and all retained snapshot references. Skip reclamation if the reference set cannot be established. Test rollback of the clock, damaged manifests and restoration of an old pack revision.

### 9. Switching fields can strand Chinese composition and leave candidate coordinates stale

**Source.** `crates/mspy-ui/src/components/field.rs:45-56`, `crates/mspy-ui/src/components/field.rs:146-162`, `crates/mspy-ui/src/components/field.rs:185-188`, `crates/mspy-ui/src/components/field.rs:411-437`, `crates/mspy-ui/src/components/field.rs:523-540`, `crates/mspy-ui/src/components/field.rs:559-565`, `crates/mspy-ui/src/shell.rs:289-297`, `crates/mspy-ui/src/views/phrases.rs:253-258` and `crates/mspy-ui/src/views/quick_add.rs:3-10`.

**Reproduction.** Begin Pinyin composition in the phrase text field. Before committing, click the code field and let it repaint. Deliver the result to the currently registered handler. The old buffer can retain its marked range while the new field receives the result. Separately, start a composition near a wrapping boundary and extend it onto another visual line.

**Impact.** An abandoned mark suppresses editing shortcuts and can prevent saving. GPUI changes custom input handlers during paint. It explicitly ends composition on transfer to a native view, while two custom fields do not take that path. Windows uses the current handler for composition updates. See `gpui-0.3.0/src/window.rs:4262-4284`, `gpui-0.3.0/src/window/native_view.rs:295-305` and `gpui_platform_windows-0.3.0/src/events.rs:733-769`. The field also omits `invalidate_character_coordinates` after edits or movement. Windows initializes candidate positioning on composition start, and the explicit refresh path is in `gpui-0.3.0/src/window.rs:7688-7697` and `gpui_platform_windows-0.3.0/src/events.rs:649-695`.

**Fix and verification.** Track the composition owner. Complete or cancel on that owner before a focus transfer, lock or removal. Defer the transfer if a result is still pending. Update candidate coordinates after layout changes, wrap, scroll and caret movement. Verify mouse switches, busy-state transitions, supplementary characters, cancellation and a wrapped composition. No direct invalid UTF-8 slice was established in the reviewed range conversion.

### 10. Windows session shutdown can bypass the worker join

**Source.** `crates/mspy-ui/src/driver.rs:34-58`, `crates/mspy-ui/src/driver.rs:123-128`, `gpui_platform_windows-0.3.0/src/platform.rs:1251-1252`, `gpui_platform_windows-0.3.0/src/platform.rs:1306-1320`, `gpui-0.3.0/src/app.rs:85`, `gpui-0.3.0/src/app.rs:1306-1323` and `gpui-0.3.0/src/app.rs:1385-1416`. See `docs/architecture.md:301`.

**Reproduction.** In a disposable session, pause a fixture commit after the first publication and initiate Windows session shutdown. When GPUI’s synchronous quit callback succeeds, the Windows backend calls `std::process::exit(0)`. The driver never reaches the code following `run`.

**Impact.** Ordinary application exit joins the worker, but OS session termination can interrupt any commit phase. Relying on post-loop cleanup overstates the guarantee for that path.

**Fix and verification.** Register a pre-quit observer that closes submission and requests a bounded worker acknowledgement. GPUI’s native observer budget is 200 ms. Keep each commit phase recoverable if the OS terminates the process sooner. Inject termination after every journal, publication and cleanup transition, then verify deterministic recovery.

### 11. Desktop configuration can block the UI, and tray failure can strand a resident process

**Source.** `crates/mspy-win/src/events.rs:78-129`, `crates/mspy-win/src/events.rs:213-219`, `crates/mspy-win/src/events.rs:239-249`, `crates/mspy-win/src/events.rs:330-346`, `crates/mspy-win/src/tray.rs:165-183`, `crates/mspy-ui/src/driver.rs:170-205` and `crates/mspy-ui/src/driver.rs:221-230`.

**Reproduction.** Delay a shell operation while the UI is configuring the desktop. The 250 ms receive timeout repeats indefinitely while the pump remains alive. If both stop-message posts fail during drop, the join lacks an independent wakeup. In a second test, enable tray residency, simulate Explorer restart and fail icon re-add. Close the fallback main window.

**Impact.** Configuration can freeze the GPUI thread. In the restart case the pump clears `installed`, but the driver keeps `resident` true and stays in explicit-quit mode. Closing the fallback window can leave the process running with no tray icon. A hotkey or another launch may still recover access.

**Fix and verification.** Use acknowledged asynchronous configuration with request IDs, a deadline and reconciliation of late acknowledgements. Provide a reliable independent stop event that also wakes the message loop. Report effective tray and hotkey state to the driver, recompute quit mode on failure and retry registration with bounded backoff. Test failed registration, failed re-add and shutdown during a popup menu.

### 12. Live reads lack allocation limits and multiline paste has quadratic layout cost

**Source.** `crates/mspy-win/src/apply.rs:176-188`, `crates/mspy-ui/src/components/field.rs:146-151`, `crates/mspy-ui/src/components/field.rs:203-206`, `crates/mspy-ui/src/components/field.rs:295-324` and `gpui-0.3.0/src/text_system/line_layout.rs:297-305`.

**Reproduction.** Use an oversized invalid file in a synthetic slot and request Load. The adapter reads to EOF and converts the buffer before the codec can reject the length. Separately, paste a long unbroken single paragraph into the multiline phrase editor. Wrapping repeatedly looks up positions from the beginning of the shaped glyph list.

**Impact.** The external import budget does not cover live slots. The editor validates the phrase limit on save, after expensive shaping and repeated scans have already run on the UI thread. Large inputs can cause memory pressure or a prolonged UI stall.

**Fix and verification.** Enforce slot-specific byte ceilings before allocation, with a bounded read and explicit oversized-file diagnostic. Protect existing unfamiliar files from writes. Apply documented field-specific input budgets before shaping, reject excessive paste visibly and preserve the current selection. Use one forward glyph traversal or a wrapping primitive. Measure layout time at increasing lengths and confirm a bounded memory footprint.

### 13. A partial pack update can remove omitted managed words without a removal preview

**Source.** `crates/mspy-core/src/engine.rs:415-429`, `crates/mspy-core/src/packs.rs:89-122`, `crates/mspy-core/src/merge.rs:107-132`, `crates/mspy-ui/src/views/import.rs:162-185` and `crates/mspy-ui/src/views/import.rs:256-283`. See `docs/mspy-protocol.md:186-190`.

**Reproduction.** Install an enabled pack containing two explicitly annotated words. Update it with one valid word and one previously installed word whose new row is rejected or skipped as ambiguous. Keep at least one accepted word so installation proceeds. Confirm the preview and apply. An unchanged managed row with no other active owner can disappear because the accepted subset becomes the complete replacement revision.

**Impact.** The review screen counts incoming rows, while the user also needs to know which installed words will be withdrawn. The existing safeguards for changed fingerprints and pre-existing user words still apply. This finding concerns unchanged manager-owned rows.

**Fix and verification.** Compute the desired union and actual removal delta before acceptance. Report affected keys and counts, distinguish partial from complete replacements and require explicit consent to withdraw entries. Preserve omitted rows by default on partial updates. Verify rejected, ambiguous, overlapping, learned and tombstoned rows independently.

## P2 · Follow-up

### 14. Reload can highlight the wrong phrase, and reverse modal focus wraps forward

**Source.** `crates/mspy-ui/src/shell.rs:299-302`, `crates/mspy-ui/src/shell.rs:384-415`, `crates/mspy-ui/src/shell.rs:682-693`, `crates/mspy-ui/src/views/phrases.rs:82-94`, `crates/mspy-core/src/codec/udp.rs:64-75` and `crates/mspy-ui/src/driver.rs:461-485`.

**Reproduction.** Select a phrase, insert a different earlier-sorting phrase into the fixture and refresh. The decoded ordinal ID may now belong to a different row. Filtering resets the index while the highlight still uses the old ID. In a modal, press Shift+Tab from the first control. The recovery branch always invokes `focus_next`.

**Fix and verification.** Clear both selection fields when the source identity changes, or remap by a verified stable key. Wrap reverse traversal to the final enabled modal control. Capture rows and matching indices together for each render. Search generation checks and the GPUI range clamps prevented establishing a reachable out-of-bounds panic in `crates/mspy-ui/src/views/phrases.rs:90`, `crates/mspy-ui/src/views/packs.rs:24`, `crates/mspy-ui/src/views/candidates.rs:49` or `crates/mspy-ui/src/views/snapshots.rs:52`. Exercise shrinking data and delayed search completion as regression cases.

### 15. Rime round trips can change phrase content, and pack counts overstate unique contribution

**Source.** `crates/mspy-win/src/dialogs.rs:71-77`, `crates/mspy-core/src/import/mod.rs:197-206`, `crates/mspy-core/src/import/mod.rs:265-269`, `crates/mspy-core/src/import/txt.rs:26-32`, `crates/mspy-core/src/import/txt.rs:45-49`, `crates/mspy-core/src/merge.rs:95-104` and `crates/mspy-ui/src/views/packs.rs:113-119`.

**Reproduction.** Export a first Rime phrase containing `a=b`, code `ms`, rank 1, using the default `.txt` extension. Re-import with automatic format selection. The equals sign prevents TSV detection, so the key becomes `a` and the remaining text contains the TSV fields. Separately, enable two packs sharing one previously absent key. Each pack increments its contribution count even though the UI labels the count unique.

**Fix and verification.** Prefer `.tsv` for Rime and recognize a valid tabular row before applying the equals-sign heuristic. Preserve a user-selected explicit format and test embedded equals signs. Count unique contributions after final ownership is known, or label the existing value as including shared entries. Check both pack orders.

### 16. The reload broadcast has a per-window timeout and no verified activation contract

**Source.** `crates/mspy-win/src/reload.rs:114-132`, `crates/mspy-win/src/apply.rs:272-292`, `crates/mspy-win/src/events.rs:224-226` and `crates/mspy-ui/src/driver.rs:221-230`. See `docs/mspy-protocol.md:229-239` and the [Microsoft SendMessageTimeoutW contract](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendmessagetimeoutw).

**Reproduction.** On an isolated desktop with several slow top-level test windows, measure the interval between publication and the adapter return. Each recipient can consume up to 250 ms. The worker remains busy during the broadcast and still reports pending activation.

**Fix and verification.** Remove the broadcast unless a supported dictionary-refresh contract is established. Preserve readback and display an honest pending-activation state. Verify that unrelated windows no longer extend the commit. The local settings-change handler only updates appearance, so no self-sustaining broadcast loop was found. The `Global\` mutex at `crates/mspy-win/src/apply.rs:217-220` also has no general administrator requirement merely because of that prefix. Microsoft scopes the special creation privilege to [file mappings and symbolic links](https://learn.microsoft.com/en-us/windows/win32/termserv/kernel-object-namespaces).

### 17. Verify icon row order and guard the known-folder failure output

**Source.** `crates/mspy-win/src/tray.rs:44-66`, `crates/mspy-win/src/discovery.rs:14-17`, `crates/mspy-win/src/native.rs:51-63` and `windows-0.62.2/src/Windows/Win32/UI/Shell/mod.rs:3301-3306`.

**Reproduction.** Use a test icon with distinct top and bottom markers and inspect the rendered result on Windows. The code reverses both arrays with `31 - y`. The strides are correct for 32 pixels, and the symmetric production glyph makes reversal difficult to see. The [Wine compatibility implementation](https://github.com/wine-mirror/wine/blob/master/dlls/user32/cursoricon.c#L1386-L1424) describes top-down device-dependent input. Native Windows orientation was not measured during this audit. For the allocation path, use a shim returning a failed HRESULT and a non-null task-allocated output pointer.

**Impact and fix.** Use `row = y` for top-down input and keep an asymmetric pixel regression test. Successful known-folder results are freed correctly. The pinned projection exposes the pointer only on success, while [Microsoft requires cleanup even on failure](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath). Use a narrow out-parameter wrapper with an RAII task-memory guard on both paths. Verify exactly one free for non-null outputs. This is a conditional cleanup gap. No actual failed-call allocation or leak was observed.

## Architectural assessment

Keep the four crates. The split between a synchronous engine, Windows adapter, GPUI front end and small launcher provides useful boundaries. The serial worker, checked binary readers, raw-record preservation and conservative ownership checks are worth retaining. Three changes matter most for production readiness.

1. **Give the complete profile transaction one owner.** Include recovery and sidecar publication in the same exclusion boundary. Keep native writer quiescence as a separate prerequisite for live UDL edits.
2. **Make destructive intent visible before committing.** Bind restore and partial-update previews to the actual data they summarize. Preserve staged work when unrelated files change.
3. **Manage Windows lifetimes explicitly.** Treat dialog ownership, active composition, effective tray state and session shutdown as observable states. Test each transition with delayed callbacks and interrupted operations.

### Checks that did not establish additional defects

- The 413 syllable strings at `crates/mspy-core/src/codec/udl.rs:6-40` matched the protocol table in order. Review of `crates/mspy-core/src/codec/mod.rs:18-65`, `crates/mspy-core/src/codec/udp.rs:23-81` and `crates/mspy-core/src/codec/udl.rs:157-233` found no verified byte-order, record-offset or padding error.
- `crates/mspy-core/src/merge.rs:21-45` protects duplicate keys, changed raw fingerprints, missing rows and tombstones. A byte-identical relearning event remains intrinsically ambiguous. The observed safeguards do not eliminate native stale saves or destructive whole-image restore.
- The UTF-16 conversion and grapheme boundary handling at `crates/mspy-ui/src/components/field.rs:8-65` and `crates/mspy-ui/src/components/field.rs:164-181` did not yield a direct slicing panic. The higher-priority issues involve focus transfer and layout cost.
- The reviewed SID buffer alignment and `LocalFree` path at `crates/mspy-win/src/instance.rs:47-70`, kernel handle ownership at `crates/mspy-win/src/native.rs:39-49`, private icon cleanup at `crates/mspy-win/src/tray.rs:33-40` and menu cleanup at `crates/mspy-win/src/tray.rs:197-205` showed no definite double-free or ownership violation. The unwind guard at `crates/mspy-win/src/events.rs:257-268` cannot catch an abort in the release profile.
- No separate startup parser or handoff-order defect was established in `crates/mspy-app/src/main.rs:6-45`. Native desktop acceptance, crash injection and release performance measurements remain outstanding.
