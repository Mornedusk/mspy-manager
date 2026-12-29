# Microsoft Pinyin on Windows 11

Local protocol notes for a Rust and GPUI dictionary manager. Measured 2026-12-29, x64, Windows 11 Pro 26H2, build **26300.10251**. Offsets are byte offsets from the start of the containing file or record. Integers are little-endian and unsigned unless stated otherwise.

## What the application can rely on

* **User-defined phrases (UDP, 自定义短语)** use `ChsPinyinEUDPv1.lex` in the roaming profile. The installed Settings writer and IME reader interoperate with the same `mschxudp` container used for import and export. `ChsPinyinUDP.lex` belongs to Windows.
* **Self-learning (UDL, 自学习词库)** uses a different, indexed format. The native Settings writer produced a file readable by the native runtime and vice versa. Directly replacing a live UDL can lose changes. A dirty native save overwrote a newer synthetic file in this test.
* **Offer validated exports and the Windows Settings import path.** Treat direct installation as experimental. Keep pin, block and history editing read-only until identifiers and lifecycle are tested against populated samples. Preserve the user's current files on any conflict.
* A private instance of the installed phrase engine took **6.91 ms median** to reload and return a changed phrase, including one retry. The desktop IME was in active use. Its restart time, on-screen visibility and exit behavior remain unmeasured. No supported public reload call was established.

## Evidence and inventory

Before any inspection of the source directory or registry, a timestamped `robocopy /E /COPY:DAT /DCOPY:DAT` backup went to `%TEMP%\mspy-research-backup\20261229-181032-091\Chs`. Relative paths, empty directories, sizes and SHA-256 digests matched for all five files, 45,116 bytes total. Keep backups private. The directory contains input history. No user phrases, history strings or sample-derived word keys are included here.

The initial `%APPDATA%\Microsoft\InputMethod\Chs\` inventory was as follows.

| Name | Bytes | Observation |
|---|---:|---|
| `ChsPinyinUDL.dat` | 11,264 | 29 primary entries, 24 occupied buckets, zero secondary entries |
| `ChsPinyinUDL.dat.bak` | 11,264 | Byte-identical at backup time |
| `ChsPinyinIH.dat` | 20,540 | 257 entries |
| `ChsPinyinPinnedCands.dat` | 1,024 | Empty PIN header |
| `ChsPinyinDeletedCands.dat` | 1,024 | Empty DEL header |
| `OnlineRoaming\` | — | Empty directory |
| `ChsPinyinEUDPv1.lex`, `ChsPinyinEUDPv2.lex`, `ChsPinyinUDP.lex`, `ChsPinyinUDL_Setting.dat` | — | Absent |

`%LOCALAPPDATA%\Microsoft\InputMethod\Chs` did not exist. During read-only observation IH grew first to 21,260 bytes, then beyond 23 KB. UDL and its backup grew to 12,288 bytes with 39 primary entries. These changes began before the synthetic tests. No test wrote to either profile directory or changed IME settings. Test files lived only in disposable directories under `docs` and were removed. Restoring the first snapshot over newer activity would discard the user's learning.

A second full snapshot at `%TEMP%\mspy-research-backup\20261229-182542-136\Chs` matched the live manifest, sizes and SHA-256 digests at 18:25:42 local time. The initial backup still had all original digests. PIN and DEL matched the initial snapshot. IH was 23,840 bytes and both 12,288-byte UDL copies matched each other. No extra profile paths or synthetic probe text were present. The three CHS registry values were unchanged.

| Component | Version | Role and evidence |
|---|---|---|
| `%SystemRoot%\System32\InputMethod\CHS\ChsIME.exe` | 10.0.26100.9818 | Running process image and two `CImeServerChs` COM registrations |
| `ChsAdvancedDS.dll` in the same directory | 10.0.26100.9818 | UDP loading, indexing, saving, lookup, settings and reload |
| `ChsPinyinDS.dll` in the same directory | 10.0.26100.10248 | UDL, PIN, DEL and IH |
| `%SystemRoot%\System32\SettingsHandlers_IME.dll` | 10.0.26100.10248 | Settings validators, import/export and native writers |

Local `ConfigHelper::GetFilePath` resolved these IDs. Resolve known folders per current user. Paths are independent of filename casing on this installation.

| ID | Resolved file |
|---:|---|
| 1 | Roaming `ChsPinyinEUDPv1.lex`, also named by Settings and used by the Pinyin engine as the user source |
| 2, 3 | Roaming `ChsPinyinEUDPv2.lex`, `ChsPinyinEUDP_Beta.lex`. Secondary path choices in initialization. The runtime also generates temporary `UDP????.tmp` copies. Do not mirror-write these paths. |
| 4, 5 | Roaming `ChsPinyinEUDP_RoamUp.lex`, `OnlineRoaming\ChsPinyinEUDP_RoamDown.lex` |
| 7, 8 | `%SystemRoot%\InputMethod\Chs\ChsPinyinUDP.lex` and `ChsDoublePinyinUDP.lex`. Built-in, never edit. |
| 11 | System `ChsPinyin.lex`, `IMED` main dictionary |
| 14, 16, 18 | Roaming `ChsPinyinUDL.dat`, `ChsPinyinUDL_Setting.dat`, `ChsPinyinIH.dat` |
| 15, 17, 19 | Corresponding beta paths |

### Configuration

`HKCU\Software\Microsoft\InputMethod\Settings\CHS` contained exactly three explicit DWORDs, `Enable Cloud Candidate`, `Enable Dynamic Candidate Ranking` and `EnableExtraDomainType`, all 1. No explicit custom path, version, self-learning, EUDP or roaming override was present. The installed read-only configuration helper returned the following effective values.

| Key or counter | Internal ID | Value |
|---|---|---:|
| `Enable Self-learning` | `0x2001A` | 1 |
| `EnableSmartSelfLearning` | `0x2001B` | 1 |
| `Enable EUDP` | `0x20024` | 1 |
| `EUDPCount`, `EUDPVisibleCount` | `0x20025`, `0x20026` | 0, 0 |
| `UDLCount`, `UDLVisibleCount` | `0x20028`, `0x20029` | 0, 0 despite nonempty UDL |

`EUDPLastUpdatedTime` and `UDLLastUpdatedTime` occur in component configuration metadata. No evidence establishes writing them as a refresh API. `HKCU\Software\Microsoft\InputPersonalization` had both `RestrictImplicitInkCollection` and `RestrictImplicitTextCollection` at 0. `TrainedDataStore\HarvestContacts` was 1. `InputMethod\Settings\Common` and `InputMethod\SHARED` had UI and cloud bookkeeping. `HKLM\SOFTWARE\Microsoft\InputMethod\CHS` exposed `Dicts` and `DuState`. The per-user `Windows\CurrentVersion\SettingSync\Groups\Language` under `Software\Microsoft` was absent. Neither cloud suggestions nor an empty roaming directory establishes whether sync is enabled. No registry writes are needed for parsing or exporting.

## UDP and EUDP

The system full-Pinyin file had 3,099 entries, 128,884 bytes. Double Pinyin had 2,992 entries, 134,654 bytes. Both use the same envelope. The user had no EUDP file to sample. The Settings path, native writer and successful type-3 user-lexicon reload establish the compatible format on this build.

### Header and offsets

| Offset | Type | Meaning |
|---|---|---|
| `00` | `[u8;8]` | ASCII `mschxudp` |
| `08` | `u32` | Format `0x00600002`. A separate legacy reader handles `0x00600001`. Reject or delegate older variants. |
| `0C` | `u32` | 1 from current writer, preserve on read |
| `10` | `u32` | Offset table start `T`, canonical `0x40` |
| `14` | `u32` | Record base `B = T + 4*N` |
| `18` | `u32` | Exclusive end `E`, canonical file length |
| `1C` | `u32` | Record count `N`, includes hidden records |
| `20` | `i64` | UTC Unix seconds from `_time64` |
| `28..40` | 24 bytes | Reserved, zero on new output |

Half-open ranges use hexadecimal endpoints. At `T` read `N` strictly increasing `u32` byte offsets **relative to B**. First is zero in canonical output. Entry `i` spans `[B+off[i], B+off[i+1])` with final boundary `E`. No final sentinel offset, BOM, inter-record padding or CRC was observed. A record may end at 2 modulo 4. Native validation requires `N > 0`, `T >= 64`, `T + 4*N <= B <= E <= file_len` and valid record bounds. Require canonical values for new files. Reject signed-end overflow by keeping `E <= i32::MAX`. No smaller hard count ceiling was established. Bound allocations separately and page UI results.

| Relative | Type | Meaning |
|---|---|---|
| `00` | `u16` | First key offset `A`, canonical 16 |
| `02` | `u16` | Lookup key offset `K`, 16 for normal full Pinyin |
| `04` | `u16` | Phrase offset `F`, 16 + 2 × (code units + 1) for one key |
| `06` | `u8` | Candidate position, 1 through 9 for user output |
| `07` | `u8` | User constructor sets 6. Built-in rows used `0x13`. |
| `08` | `u8` | Additional metadata, user constructor sets 0 |
| `09` | `u8` | Zero means visible to `UpdateEUDPCount`. Preserve hidden records. |
| `0A` | `u16` | Reserved, zero on new output |
| `0C` | `u32` | Seconds since 2000-01-01 00:00:00 UTC |
| `10..` | UTF-16LE | Optional first key, lookup key, phrase, each NUL-terminated |

Require even offsets and `16 <= A <= K < F < record_len`. When `A == K` both keys share one string. Otherwise `[A,K)` holds a separate key. Decode `[K,F)` and `[F,end)` including their terminators. Compare lookup keys as ordinal UTF-16 units and keep equal keys contiguous. Both installed tables are sorted by the second key. Preserve tie order and unknown metadata. Full Pinyin had `A == K` throughout, while 1,850 double-Pinyin entries had distinct offsets. Built-in ranks include 231, so preserve raw bytes on read. Do not apply user-editor constraints to system dictionaries.

### Input rules and compatibility

* New keys must match `^[a-tw-z][a-z]{0,63}$`. The Settings legality predicate rejected initial `u` or `v`, capitals and digits. It separately accepted 65 lowercase letters, but runtime lookup clamps to 64. A 64-letter key worked, 65 did not match. Reject empty keys in the application.
* Use 1–64 UTF-16 units as a conservative phrase limit for the Settings UI, reject embedded NUL and unpaired surrogates, and never truncate a pair. The [Microsoft Q&A report](https://learn.microsoft.com/zh-cn/answers/questions/4025969/question-4025969) describes a 64-character UI limit. Native lookup and serialization also round-tripped 65 and 256 BMP units and a supplementary-plane character. Preserve longer valid imported phrases. The writer uses a `0xC00`-byte record buffer. Enforce that total including all terminators on any compatibility writer.
* Preserve exact phrase text and native macro syntax. Do not execute macros in a preview. A safe deduplication key is both key strings plus exact phrase. Surface position collisions and hidden records for review.
* For ordinary user output, build the header and offsets in a checked second pass after sorting. Count UTF-16 code units, never Rust UTF-8 bytes. Use timestamp epochs separately. The record epoch differs by 946,684,800 seconds from Unix time.

## UDL

### Disk image

| Offset | Type | Meaning |
|---|---|---|
| `0000` | `u32` | Magic `0x8188AA55` |
| `0004` | `u32` | Format `0x00600002` |
| `0008` | `u32` | Complete marker `0xAA55AA55`. Zero is dirty or incomplete. |
| `000C` | `u32` | Primary count `N <= 20_000`, including tombstones |
| `0010` | `u32` | Secondary count `M <= 2_048`. No populated secondary sample. |
| `0014` | `u32` | Last save, seconds since 2000 UTC |
| `0018..0400` | bytes | Preserve. All zero in initial sample. |
| `0400..2400` | `[u32;2048]` | Prefix counts followed by unused or unclassified space. The primary index only needs slots 0 through 727. |
| `2400..` | 60-byte records | `N` primary records then `M` secondary records |
| tail | bytes | Round combined payload up to 1,024 bytes. Zero new slack. |

Canonical file size is `0x2400 + ((60*(N+M) + 1023) & !1023)`. The reader accepts at least this much and limits the logical end to `0x145380`. The initial file uses 9,216 + 1,740 + 308 bytes. The in-memory image is different. The native loader copies the first 9,216 bytes, then places the contiguous record block at `0x127380 - 60*N` within a `0x145380`-byte mapping. The writer performs the inverse. Never dump a memory mapping directly to disk. No CRC was present in these routines. The complete marker is a publication guard.

### Primary record

| Offset | Type | Meaning |
|---|---|---|
| `00` | `u32` | Entry time, seconds since 2000 UTC |
| `04..08` | `[u8;4]` | Up to three folded ASCII initials, zero-padded |
| `08` | `u8` | Source or state byte. Constructor accepts distinct modes. Preserve. |
| `09` | `u8` | Learning weight or state. Values 0 and 4 reproduced. No evidence of an unconstrained frequency counter. |
| `0A` | `u8` | Length `L`. Payload capacity 12, native word lookup requires at least 2. |
| `0B` | `u8` | `5A` active, `AA` deleted, preserve unknown values |
| `0C` | `[u16;L]` | UTF-16LE word, length-delimited, no terminator |
| `0C + 2*L` | `[u16;L]` | One zero-based syllable ID per unit. Zero means `a`. |
| `0C + 4*L .. 3C` | bytes | Unused. May hold stale text. Never scan to NUL, display or log this tail. |

All 29 initial records had state bytes `00 04`, marker `5A` and valid IDs. Thirteen had nonzero unused tails. Native construction with source values 0, 1, 2, 3 produced state pairs `00 04`, `01 00`, `02 00`, `03 04` respectively. Relearning a source-1 record via mode 0 can change the source to 3. Deletion changes the marker to `AA` and refreshes the timestamp. Do not infer provenance solely from the source byte. For new UDL entries restrict to 2–12 BMP Hanzi, one known reading per unit, without surrogates or NUL. Reject ambiguous or missing readings. Use UDP for arbitrary text and emoji.

### Index construction

1. Map each explicitly chosen syllable to the table below. Take the first ASCII letter of each of the first three syllables. Fold `f,w → h` and `n,r → l`. Retain other letters and zero-pad to four bytes.
2. For up to two folded initials calculate `acc = 27*acc + (letter - 'a' + 1)` from zero. The bucket is `acc - 1`. For a two-letter prefix this is `27*(first-'a'+1) + (second-'a')`. The native routine clamps to `a..z`. Reject nonletters in authored data.
3. A bucket's u32 at `0x400 + 4*bucket` is a count. Its first primary record has index equal to the sum of all preceding counts. The native insertion routine shifts earlier buckets and inserts at the front of the selected bucket. Maintain ascending bucket order, preserve the relative order of untouched rows and avoid assuming a third-letter or frequency sort.
4. Compare the reconstructed histogram against disk and validate contiguous ranges. Every initial and subsequent observed primary record matched the folded initials. All counts and bucket ranges matched in the 29- and 39-entry images. Treat nonzero secondary counts or unexpected index data as read-only until their semantics are established.

For synthetic `测试` with readings `ce shi`, IDs are 26 and 300. Initials `cs` select bucket 99, so the count lives at `0x58C`.

### Complete syllable ID table

Split on ASCII whitespace and enumerate from zero. This order came from the build's `ChsPinyinDS` table at RVA `0x82690`, used by `DictUdx::AddWordWorker`. `0x19C` is the last index. Do not resort, add tones or silently substitute another Pinyin library's numbering.

```text
a ai an ang ao ba bai ban bang bao bei ben beng bi bian biao bie bin bing bo bu ca cai
can cang cao ce cen ceng cha chai chan chang chao che chen cheng chi chong chou chu chua
chuai chuan chuang chui chun chuo ci cong cou cu cuan cui cun cuo da dai dan dang dao de
dei den deng di dia dian diao die ding diu dong dou du duan dui dun duo e ei en eng er
fa fan fang fei fen feng fiao fo fou fu ga gai gan gang gao ge gei gen geng gong gou gu
gua guai guan guang gui gun guo ha hai han hang hao he hei hen heng hong hou hu hua huai
huan huang hui hun huo ji jia jian jiang jiao jie jin jing jiong jiu ju juan jue jun ka
kai kan kang kao ke kei ken keng kong kou ku kua kuai kuan kuang kui kun kuo la lai lan
lang lao le lei leng li lia lian liang liao lie lin ling liu lo long lou lu luan lue lun
luo lv ma mai man mang mao me mei men meng mi mian miao mie min ming miu mo mou mu na
nai nan nang nao ne nei nen neng ni nian niang niao nie nin ning niu nong nou nu nuan
nue nun nuo nv o ou pa pai pan pang pao pei pen peng pi pian piao pie pin ping po pou pu
qi qia qian qiang qiao qie qin qing qiong qiu qu quan que qun ran rang rao re ren reng
ri rong rou ru rua ruan rui run ruo sa sai san sang sao se sen seng sha shai shan shang
shao she shei shen sheng shi shou shu shua shuai shuan shuang shui shun shuo si song sou
su suan sui sun suo ta tai tan tang tao te tei teng ti tian tiao tie ting tong tou tu
tuan tui tun tuo wa wai wan wang wei wen weng wo wu xi xia xian xiang xiao xie xin xing
xiong xiu xu xuan xue xun ya yan yang yao ye yi yin ying yo yong you yu yuan yue yun za
zai zan zang zao ze zei zen zeng zha zhai zhan zhang zhao zhe zhei zhen zheng zhi zhong
zhou zhu zhua zhuai zhuan zhuang zhui zhun zhuo zi zong zou zu zuan zui zun zuo
```

### Settings import, export and merging

`SettingsHandlers_IME` implements `ExportSelfLearnedPhrases::ExportFile` using `DictUdx::GetSortedVisibleCandItems` and a separate UDX writer. The visible enumeration skips `AA`. The import handler opens a UDX file, enumerates visible entries and uses `DictUdx::AddWord`. Both Settings and runtime writers produced a 10,240-byte image for the one-entry test and each side's file reader accepted the other side's output. An export may filter or rearrange records. Use a byte backup for disaster recovery.

The desktop `ChsPinyinDS::SetCustomData` path checks `ChsPinyinUDL_Setting.dat` (path ID 16), calls `CandidateManagerCore::MergeUserDict` and attempts `DeleteFileW` on successful merge. That routine opens the staged dictionary, enumerates candidates and adds words into the current dictionary. This is a concrete staging mechanism. The running service's trigger and successful consumption were not tested, so never overwrite a pending staging file or promise an immediate import. Disappearance alone cannot prove all entries survived.

**Pack policy**

1. Retain an application-side manifest per pack, including pack version, exact UTF-16 word plus reading IDs, and the original imported row fingerprint. Preserve all unrelated rows, variants and tombstones. A live row carries no reliable pack identifier.
2. Read a stable current snapshot, validate both counts, marker, length, histogram, ordering and all record boundaries. A divergent backup or active writer is a conflict to investigate. Never rebuild an unknown secondary section.
3. Prefer a Settings import of only genuinely new rows. The runtime checks both word and reading when supplied. A newer duplicate can update the time, weight and marker. Exclude existing keys and user-deleted keys from the delta. Skip removals on upgrade unless ownership is certain and the user explicitly requests deletion. A pack entry learned or edited since installation belongs to the user.
4. Check headroom including tombstones before importing. The native insertion path can call `RemoveNruEntry` at 20,000. Avoid automatic eviction and avoid assuming split imports create extra capacity. Keep excess entries in app storage or offer separate UDP exports with explicit user choice.
5. On re-read, compare keys and readings, preserve newer learning, and report missing rows. Do not restore a stale snapshot automatically while other writers are active.

## Pinned and deleted candidates

Both live files contained only an empty header. Native header checks and entry constructors plus the search and insertion code establish the following build-specific layout. Populated identifiers were never taken from a user's dictionary.

| Offset | Type | Meaning |
|---|---|---|
| `00` | `[u8;4]` | `PIN ` or `DEL ` including trailing space |
| `04` | `u32` | Format 2 |
| `08, 0C, 10` | three `u32` | Checked compatibility tuple. Here `6, 0, 0x00080F86`, matching the main `IMED` lexicon fields at `+4, +0C, +10`. Do not transplant between dictionary versions. |
| `14` | `u32` | Entry count `N` |
| `18` | `u32` | Timestamp, seconds since 2000 UTC |
| `1C` | `u32` | Zero in samples, preserve |
| `20` | `u32` | Complete marker `0xAA55AA55` |
| `24..400` | bytes | Reserved, zero in samples |
| `400..` | records | File size `1024 + align_up(N*stride,1024)` |

**PIN** uses packed 102-byte records with no alignment between rows.

| Offset | Bytes | Meaning |
|---|---:|---|
| `00` | 8 | Opaque candidate identifier |
| `08` | 4 | Timestamp since 2000 UTC |
| `0C` | 1 | Type 0 for MDX, 8 or 24–27 taken by the UDL-style branch |
| `0D` | 1 | Key length, at most 64 |
| `0E..4E` | 64 | Narrow input key. Native conversion uses `WideCharToMultiByte`. Synthetic ASCII was byte-identical. Bound by length. |
| `4E..66` | 24 | MDX stores a u32 reference at the start. UDL-style stores up to 12 UTF-16 units, zero-filled when shorter. |

Binary search compares the key with `strncmp(...,64)`, then the unsigned 64-bit identifier. A synthetic `ceshi` key and `测试` payload were produced by the native UDL-style constructor, while the MDX constructor put its reference at `+0x4E`. These tests establish field placement only.

**DEL** uses 8-byte records, an unsigned 32-bit identifier at `+0` and a 32-bit timestamp at `+4`. Native binary search orders by ascending identifier. No text field or candidate index derivation was established. No hard PIN/DEL capacity or CRC was found. Enforce checked bounds and preserve opaque values. Never invent identifiers from a word hash.

## Input history

`ChsPinyinIH.dat` starts with `u32` magic `0x8088AA55`, version `0x00600002`, marker `0xAA55AA55` and count `N` at `+0x0C`, limited to 8,192. The observed file size was exactly `0x1400 + 60*N`. A 4,096-byte bitmap at `0x400` marks single-character histories in U+4E00 through U+9FA5. For `j = unit - 0x4E00`, set bit `j & 7` at byte `0x400 + (j >> 3)`. Rebuilding it matched all 4,096 bytes and 60 set bits.

Records start at `0x1400`. Each has `u16 length` at 0, a second u16 at 2 (observed zero), `u32` timestamp at 4 and a usage counter at 8 that increments up to 4. The word is at `+0x0C` in a fixed 12-unit UTF-16 array and syllable IDs at `+0x24` in another fixed 12-unit array. Validate 1–12 and respect length. For a privacy-conscious UI expose counts first and require a deliberate choice to display text. `InputHistQueue2::Clear` exists internally. No supported standalone clear API or safe live file deletion was verified. Use Windows privacy/settings controls with their stated scope. Avoid truncating or blanking a live file.

## Reload, locks and overwrite tests

### Live observations

Two `ChsIME.exe` processes, one `TextInputHost.exe` and one `ctfmon.exe` were present in the interactive session. One ChsIME image could be resolved with limited query access. The other denied that access. Restart Manager `RmRegisterResources` and `RmGetList` returned success and zero owners separately for each of the five files. A brief `CreateFileW(GENERIC_READ, share=0, OPEN_EXISTING)` probe and a separate `DELETE` access probe sharing read/write/delete succeeded on each file. Neither probe changed file contents. These results exclude a conflicting continuous file lock at that instant. They do not exclude anonymous mappings, cached data or later flushes. The EUDP source was absent and could not be probed for handles.

`HKCR\CLSID\{6a498709-e00b-4c45-a018-8f9e4081ae40}` and `{81d4e9c9-1d3b-41bc-9e6c-4b40bf79e35e}` register `CImeServerChs` as a local server. `{5593941A-F61C-49C3-85F1-D00EBF0D4EB2}` registers the in-process `ChsAdvancedDS.dll`. These registrations provide no verified public refresh method. No documented TSF compartment, registry write or [WM_SETTINGCHANGE](https://learn.microsoft.com/windows/win32/winmsg/wm-settingchange) contract for reloading these dictionaries was established. No broadcast, registry toggle, process termination or fake keystroke was used.

### Native mechanism

`AdvancedDS::SetCustomData` compares a four-byte value with its cached value. When different, it ensures the UDP engine exists, then calls the virtual `ReloadEUDPFiles` and `ReloadSettings` methods if initialized. A repeated value skips this work. The 16-byte branch is a separate path. This belongs to the private IME service interface. It is not a Windows message or an external Rust API.

On startup `CHSPinyinUdpEngine::ReloadUdpFiles` loads built-ins and, when present, copies the user's EUDP source to a temporary file and maps that copy as type 3. `ReloadEUDPFiles` compares both halves of the source and temporary file's `ftLastWriteTime`. If different it can unmap the old copy, delete it, copy the source, remap and update counts. A copy-back branch exists if the resulting timestamps do not agree. A missing source can leave the cached table intact. The Settings import path has stronger structure checks than the type-3 runtime path. Validate before writing.

### Isolated measurements on this machine

Tests ran in a disposable local process using the installed Microsoft DLLs against synthetic files only. Public symbols identified the routines. The harness used the base UDP engine table with the base no-op count callback so registry counters were never written. The user-source path and temporary mapping path were both private. The engine returned the expected phrase through `GetEntries` after loading. No process injection or live desktop edit was involved.

* `ztestms` → `微软拼音测试短语`, position 1, passed runtime and Settings validators. Both native writers reproduced the 118-byte file except for the eight-byte header clock. Initial reload plus lookup took 2.10 ms in the benchmark run.
* An atomic replacement with identical last-write time kept the previous phrase even after a successful reload return. With changed time the first reload returned `0x80070002` and the lookup was empty. The temporary copy had already disappeared on close before explicit deletion. A second call loaded the new phrase. This happened in **100/100** timed updates on this private instance. A production host may have different handle lifetimes.
* Each iteration staged a new one-row lexicon in a sibling file, flushed and called `fsync`, assigned a distinct modification time, then used Windows `os.replace`. The old phrase remained visible before explicit reload. Timing used `perf_counter_ns`. The combined column excludes that diagnostic stale lookup. Every post-reload query returned the new phrase.
* After replacing the source once more without loading it, `DisposeUDPLexicon` left the new source intact and removed the temporary copy. This tests disposal only. Other save paths exist.

| 100 iterations, milliseconds | Min | Median | p95 | Max |
|---|---:|---:|---:|---:|
| Stage, flush, set mtime and replace | 12.36 | 23.58 | 32.28 | 52.67 |
| Reload, retry and verify by lookup | 3.18 | 6.91 | 11.78 | 12.71 |
| Sum per iteration | 17.88 | 31.22 | 42.35 | 59.58 |

For UDL the native record constructor built a synthetic one-row dictionary A. The native save and open routines round-tripped it. A separate one-row dictionary B replaced it atomically and the reader returned B. Saving A's still-dirty memory image overwrote B. Repeating the replacement with A's complete marker set left B intact. The full `DictUdx::Save` path can write the backup and primary from in-memory state. This proves the stale-save hazard even when a file can be opened exclusively. It does not establish that every process exit invokes a dirty save.

### Shipping behavior and remaining live test

The active desktop was learning during the investigation. Exact rollback and concurrent learning cannot both be guaranteed by restoring an earlier byte image. The tests therefore exercised the real codecs and cache in isolation. **No end-to-end ChsIME hot-reload, exit or respawn latency is claimed.** There is no verified clean-stop API here. Do not ship a timed kill-and-restart sequence based on these measurements.

1. Use Windows Settings → Microsoft Pinyin → Lexicon and self-learning for user-mediated import. Generate a temporary export outside the watched directory. Keep the last successful model displayed until readback confirms changed entries. An unchanged source mtime or an empty lookup warrants another readback, never an automatic destructive reset.
2. For an isolated desktop acceptance run, back up the entire tree, verify the manifest, ensure no active composition or other writer, and establish a negative candidate baseline. Record every relevant process identity and file hash. Test the running-engine path and an orderly session shutdown separately. Verify both a changed lookup and persistence after exit. Measure from successful replace to the first verified candidate, and separately to process creation. Report a timeout or unverified state explicitly.
3. For an offline replacement, first let the owner finish and exit cleanly. Wait for the last save, re-snapshot, re-merge and abort on unexpected changes. Hold an application-level per-user lock, use a unique same-directory `create_new` file, write and `sync_all`, close, parse again and verify a distinct last-write time. Recheck the destination fingerprint immediately before `ReplaceFileW` for an existing file, or a non-replacing same-volume rename if absent. Keep a separate verified recovery copy. File-level replacement cannot atomically publish both UDL and its backup. Prefer the official import path.
4. Let Windows activate the IME normally on the next input session. Verify the candidate without committing text, then verify sustained file integrity after a later save. Do not start `ChsIME.exe` by guessing command-line flags or terminate `ctfmon`, `TextInputHost` or protected processes. If a trial cannot be isolated, do not start the live write.
5. In a controlled trial restore the exact pretrial bytes, metadata and original absence of temporary/source files after the owner has stopped. Check every path, size and SHA-256. On concurrent edits preserve both snapshots and stop for reconciliation. Do not report success from a changed PID, successful rename, file deletion or registry counter alone.

## Rust layout and tests

Use checked little-endian readers over byte slices. Do not cast file contents to aligned structures. Keep unknown data in the original byte buffer or an opaque read-only variant. Keep I/O, sorting and hashing off the GPUI thread. Return counts, conflict state and redacted errors to the UI.

```rust
struct UdpRow {
    original_key: Vec<u16>,
    lookup_key: Vec<u16>,
    phrase: Vec<u16>,
    rank: u8,
    metadata: [u8; 5], // +7 through +11
    timestamp_2000: u32,
}

struct UdlRow {
    raw: [u8; 60], // preserve existing opaque fields and tails privately
    word: Vec<u16>,
    syllables: Vec<u16>,
}

fn read_u32(buf: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    Some(u32::from_le_bytes(buf.get(at..end)?.try_into().ok()?))
}

fn udl_disk_len(n: usize, m: usize) -> Option<usize> {
    if n > 20_000 || m > 2_048 { return None }
    let payload = n.checked_add(m)?.checked_mul(60)?;
    0x2400usize.checked_add(payload.checked_add(1023)? & !1023usize)
}

fn bucket(key: &[u8]) -> Option<usize> {
    let mut acc = 0usize;
    for &ch in key.iter().take(2) {
        let c = match ch {
            b'f' | b'w' => b'h',
            b'n' | b'r' => b'l',
            b'a'..=b'z' => ch,
            _ => return None,
        };
        acc = 27 * acc + usize::from(c - b'a' + 1);
    }
    acc.checked_sub(1)
}
```

Avoid deriving `Debug` for private rows in production. Never put word contents in telemetry. Use `String::from_utf16` for strict decoding and `encode_utf16` for encoding. Preserve undecodable raw rows in backups. Fail closed for edits. Record bounds must be proven before slicing or allocating. Use checked epoch subtraction and `u32::try_from`. Avoid lossy conversion of dates before 2000.

### Hex fixtures

All vectors are synthetic. They were reconstructed from this Markdown and checked against the installed readers or PIN/DEL header predicates. For sparse vectors allocate the specified number of zero bytes, then copy each hex run at the byte offset on the left. Offset labels are hexadecimal. All unstated bytes remain zero.

**UDP, 118 bytes** with one row, position 1, code `ztestms`, phrase `微软拼音测试短语`. The fixed times are test values.

```text
0000  6d 73 63 68 78 75 64 70 02 00 60 00 01 00 00 00
0010  40 00 00 00 44 00 00 00 76 00 00 00 01 00 00 00
0020  80 43 6d 68 00 00 00 00
0040  00 00 00 00 10 00 10 00 20 00 01 06 00 00 00 00
0050  00 00 00 30 7a 00 74 00 65 00 73 00 74 00 6d 00
0060  73 00 00 00 ae 5f 6f 8f fc 62 f3 97 4b 6d d5 8b
0070  ed 77 ed 8b 00 00
```

The native disk reader accepted this **empty 9,216-byte UDL**.

```text
0000  55 aa 88 81 02 00 60 00 55 aa 55 aa 00 00 00 00
0010  00 00 00 00 00 00 00 30
```

For a **10,240-byte UDL with one word**, start with the empty fixture, extend with zeros and overlay the following. The word is `测试`. Expect `bucket(b"cs") == Some(99)` and IDs `[26,300]`.

```text
000c  01 00 00 00
058c  01 00 00 00
2400  00 00 00 30 63 73 00 00 00 04 02 5a 4b 6d d5 8b
2410  1a 00 2c 01
```

The **empty 1,024-byte PIN** passed the native header check with the installed compatibility tuple.

```text
0000  50 49 4e 20 02 00 00 00 06 00 00 00 00 00 00 00
0010  86 0f 08 00 00 00 00 00 00 00 00 30 00 00 00 00
0020  55 aa 55 aa
```

For an **empty 1,024-byte DEL**, apply the following overlay to the empty PIN fixture. Its own header predicate accepted this tuple.

```text
0000  44 45 4c 20
```

Negative cases should cover truncated tables, multiplication overflow, overlapping offsets, odd UTF-16 offsets, missing terminators, initial `u` and `v`, rank 0 or 10 on user creation, invalid surrogate boundaries, 65-letter keys, unknown versions, incomplete markers, UDL length 13, ID 413, inconsistent histogram, a tombstone, nonzero secondary count, 20,001 primary entries and changed main dictionary compatibility fields. A round trip of an untouched row must preserve bytes, including opaque values. New rows must start zero-filled.

### Evidence trail

The following RVAs identify the measured builds for audit. These are private implementation details and must not become hard-coded calls in the product. Names were correlated with matching public PDBs from the [Microsoft symbol server](https://msdl.microsoft.com/download/symbols/), local PE imports and disassembly.

| Module | Routines or evidence |
|---|---|
| `ChsAdvancedDS` | `GetFilePath 29774`, `GetIMESettings 16800`, `ReloadUdpFiles 1A2C0`, `SetCustomData 1AE60`, `UpdateEUDPCount 1C020`, `GetEntries 355B0`, `LoadUDPLexicon 35BA8`, `ReloadEUDPFiles 362F0`, `SaveUDPEntries 36710`, `ValidateFileStructure 36FE8` |
| `ChsPinyinDS` | `SetCustomData 1B6B0`, `Timestamp64To32 2D270`, `AddWordWorker 2F7A4/2F944`, `DeleteWord 3044C`, bucket `3091C`, `IsDataValid 31884`, `Save 32E70`, record constructor `33430`, disk reader/writer `3355C/3360C`, `MergeUserDict 3A06C`, PIN/DEL checks `4C820/4C860`, searches `587C4/58844`, PIN constructors `58D18/58DBC`, `InputHistQueue2::AddWord 2F3CC` |
| `SettingsHandlers_IME` | `ExportFile 40F9C`, UDL import `53E20`, EUDP import `64400`, `IsEUDPAbbrevLegal 7CDEC`, UDP constructor `8F034`, writer `90540`, validator `90DA0`, UDL reader/writer `941A4/942D0` |

Background sources include [Microsoft's IME guide](https://support.microsoft.com/en-gb/windows/hardware/input-devices/microsoft-simplified-chinese-ime), the [historical UDP comparison](https://github.com/studyzy/imewlconverter/issues/25) and [community UDL observations](https://github.com/studyzy/imewlconverter/issues/58). Local codec results above take precedence for this build.
