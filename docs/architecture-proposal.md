# RetroGameSync — Technical Architecture Proposal (PCSX2 first)

Status: Draft 1 · 2026-12-05 · Analysis phase (no implementation)

This document proposes how an independent companion application, **RetroGameSync**, can synchronize
PCSX2 save data across machines and operating systems **without modifying the PCSX2 emulation core**.
It is based on a read-only analysis of the local PCSX2 source tree at `../PCSX2`.

**Conventions**

- Source references are relative to the PCSX2 root, written as `path/file.cpp:line Function`.
  The local clone is not a git checkout, so the line numbers refer to that snapshot and may drift in
  other PCSX2 versions.
- **[V]** = verified by reading the code. **[I]** = inference, e.g. from C runtime or OS semantics,
  or behaviour that only shows at runtime. Every [I] item needs a runtime test before we rely on it
  (see §11).

---

## 1. Executive summary

1. **PCSX2 offers no external API for memory cards.** It cannot be told to flush, eject, lock or
   reload a card from outside, and it sends no notifications. PINE has no memory-card messages
   (`pcsx2/PINE.cpp:144-163`) [V].
2. **Card files are only consistent on disk while no VM is running.**
   - Folder cards keep writes in RAM and flush them about 2 *emulated* seconds after the last access.
     Nothing is flushed while the emulator is paused.
   - Raw cards are written through an unflushed C stdio stream, and a PCSX2-specific checksum is
     written into the image on close.
   - `.bin`/`.mc2` cards are run from a temporary `<name>x` copy that is only converted back on close.
   - Cards are closed in `VMManager::Shutdown` (`pcsx2/VMManager.cpp:1755`) before
     `Host::OnVMDestroyed` (`:1784`) [V].
3. **PCSX2 never notices external changes while a card is open.** A card is only (re)read on open or
   reopen (`pcsx2/SIO/Memcard/MemoryCardFolder.cpp:232 LoadMemoryCardData`) [V]. So we cannot inject
   downloaded data during a game session.
4. **Recommended model: "sync at the session boundary".**
   - RetroGameSync pulls before PCSX2 starts and pushes after it exits.
   - Primary mode: a **launcher wrapper** that starts `pcsx2-qt -batch`. In batch mode the process
     exits after VM shutdown, and only after the cards are closed
     (`pcsx2-qt/MainWindow.cpp:2665-2669`) [V].
   - Secondary mode: a **passive watcher** that syncs only while no PCSX2 process is running.
5. **Sync units:**
   - Raw cards: the **whole image file**.
   - Folder cards: **one PS2 save directory**, including its `_pcsx2_*` sidecar files. This gives
     per-game granularity and fewer conflicts.
6. **Licensing:** PCSX2 is GPL-3.0-or-later. RetroGameSync stays license-independent if it
   *reimplements* the documented formats and talks to PCSX2 only as a separate process. Copying
   PCSX2 code would make the result GPL-3.0+ (§10).

---

## 2. Memory card architecture in PCSX2

### 2.1 Card types and detection

- Two enums exist [V]:
  - `MemoryCardType { Empty, File, Folder }` (`pcsx2/Config.h:244`)
  - `MemoryCardFileType { Unknown, PS2_8MB … PS2_64MB, PS1 }` (`pcsx2/Config.h:252`)
- **The type is detected at runtime, not configured** (`FileMcd_SetType`,
  `pcsx2/SIO/Memcard/MemoryCardFile.cpp:585`) [V]:
  - An existing **directory** is a Folder card.
  - Anything else is a File card.
  - A missing file is created as an 8 MB card (`FileMemoryCard::Open`, `MemoryCardFile.cpp:288-296`).
- A directory counts as a folder card only if it contains `_pcsx2_superblock`
  (`FileMcd_IsFolder`, `MemoryCardFile.cpp:859`) [V].
- Extensions listed in the UI are `.ps2 .mcr .mcd .bin .mc2` (case-sensitive match,
  `FileMcd_GetAvailableCards`, `MemoryCardFile.cpp:950-953`) [V].

| Format | Size / layout | Notes |
|---|---|---|
| `.ps2` / `.mcd` (PS2 raw, with ECC) | n × 1,081,344 bytes (528-byte pages; 8/16/32/64 MB) | Size derived from file length (`GetSizeInfo`, `MemoryCardFile.cpp:414`) |
| `.bin` / `.mc2` (PS2 without ECC) | n × 1,048,576 bytes | Converted to a raw temp file `<name>x` on open and back on close (`MemoryCardFile.cpp:298-309`, `:361-366`) |
| PS1 card | exactly 131,072 bytes | Detected by size only (`MemoryCardFile.cpp:334`) |
| Folder card | directory, emulated as 8 MB | PS2 only, `IsPSX()` is always false (`MemoryCardFolder.cpp:719`) |

### 2.2 Configuration and locations

- **Data root** (`EmuFolders::SetDataDirectory`, `pcsx2/Pcsx2Config.cpp:2226-2300`) [V], first match wins:
  1. **Portable mode:** `portable.ini`/`portable.txt` next to the executable, or `-portable`
     (`ShouldUsePortableMode`, `Pcsx2Config.cpp:2205-2216`).
  2. **Custom path:** `-datapath <dir>`, which gives `<dir>/PCSX2` (`pcsx2-qt/QtHost.cpp:2229`,
     `Pcsx2Config.cpp:2272`).
  3. **Windows:** `Documents\PCSX2`.
  4. **Linux:** `$XDG_CONFIG_HOME/PCSX2`, or `~/.config/PCSX2`.
  5. **macOS:** `~/Library/Application Support/PCSX2`.
- **Settings file:** `<DataRoot>/inis/PCSX2.ini` (`Pcsx2Config.cpp:2295`, `pcsx2-qt/QtHost.cpp:1368`) [V].
- **Memory card directory** [V]:
  - `[Folders] MemoryCards`, default `memcards`, relative to DataRoot or absolute
    (`EmuFolders::LoadConfig`, `Pcsx2Config.cpp:2329-2347`).
  - Read from the **base settings layer only**, so it cannot be set per game
    (`VMManager.cpp:892 Internal::UpdateEmuFolders`).
- **Slot assignment** [V]:
  - Section `[MemoryCards]`, keys `Slot1_Enable`, `Slot1_Filename`, `Slot2_*` and
    `Multitap{1,2}_Slot{2,3,4}_*` (`Pcsx2Config::LoadSaveMemcards`, `Pcsx2Config.cpp:2077-2097`).
  - Defaults are `Mcd001.ps2` and `Mcd002.ps2` (`FileMcd_GetDefaultName`, `MemoryCardFile.cpp:245`).
  - These keys **are layered**: a per-game INI at `gamesettings/<SERIAL>_<CRC>.ini` overrides them
    (`VMManager::GetGameSettingsPath`, `VMManager.cpp:820-831`; `UpdateGameSettingsLayer`, `:989-1054`).
  - The full card path is `Path::Combine(EmuFolders::MemoryCards, filename)`, so a filename is always
    relative to the memcards folder (`Pcsx2Config.cpp:2107 FullpathToMcd`) [V].
- **Swapping cards in the UI** writes new slot filenames into the *base* INI
  (`FileMcd_Swap`, `MemoryCardFile.cpp:686-688`) [V].

**Consequence for RetroGameSync:** a "which card does game X use" resolver must:
- resolve the data root (portable, custom or OS default),
- parse `PCSX2.ini`,
- overlay the matching `gamesettings/*.ini`,
- and treat multitap slots as additional cards.

### 2.3 Raw (file) cards — `FileMemoryCard`

- **Open mode** [V]:
  - `OpenSharedCFile(fname, "r+b", DenyWrite)` (`MemoryCardFile.cpp:309/313`).
  - On Windows that is `_wfsopen(..., _SH_DENYWR)`: other processes can read but not write
    (`common/FileSystem.cpp:1067-1093`).
  - On Linux and macOS it is a plain `fopen` with **no locking** (`FileSystem.cpp:1100`).
- **Handle lifetime:** the file is held open from `FileMcd_EmuOpen` (`MemoryCardFile.cpp:607`) to
  `FileMcd_EmuClose` (`:619`), i.e. the whole VM session [V].
- **Write path** (`FileMemoryCard::Save`, `MemoryCardFile.cpp:441`) [V]:
  1. Read the existing bytes and AND them with the new data (NAND emulation).
  2. Update a rolling XOR checksum `m_chksum`.
  3. Write with `fwrite`, with **no `fflush` and no fsync**.
- **No periodic flush:** the File case of `FileMcd_NextFrame` is commented out (`:806-808`) [V].
- **PCSX2-specific in-image checksum** [V]:
  - On open, a u64 is read from offset `0x210` (`MemoryCardFile.cpp:335-342`).
  - On close it is written back (`:355-356`), so **every close writes to the image**.
  - [I] The mtime therefore changes even if the game never saved, so mtime is useless as a
    change signal. Use content hashes instead.
- **Change signal:** the only one is an OSD/log message, `"Memory Card '…' was saved to storage."`,
  rate-limited to once every 5 s (`MemoryCardFile.cpp:494-504`) [V].

### 2.4 Folder Memory Card — `FolderMemoryCard`

**On-disk layout** (`pcsx2/SIO/Memcard/MemoryCardFolder.cpp`) [V]:

```
<Card>.ps2/                         # host directory = card
├── _pcsx2_superblock               # binary 8 KiB block 0 (FlushSuperBlock :1204, read :237-245)
├── BASLUS-20946xyz/                # one host dir per PS2 save directory
│   ├── <file>                      # raw PS2 file contents
│   ├── _pcsx2_index                # YAML: $ROOT + per-file {order, timeCreated, timeModified}
│   ├── _pcsx2_meta_directory       # optional 512-byte dir entry (non-default mode/attr/name)
│   ├── _pcsx2_meta/<file>          # optional 512-byte file entry (same rule)
│   └── _pcsx2_deleted_<file>       # soft-delete tombstone (rename), :1399-1406
└── <files in card root are ignored> (AddFolder :472-475)
```

- **Virtual card in RAM:**
  - At every open, PCSX2 builds a virtual 8 MB card in memory: FAT, indirect FAT, backup blocks and
    directory entries (`CreateFat` `:277`, `CreateRootDir` `:298`, `AddFolder`/`AddFile`).
  - The FAT is **never persisted**. The folder tree *is* the card [V].
- **What gets loaded** [V]:
  - Anything named `_pcsx2_*` is skipped on load (`GetOrderedFiles` `:1801`).
  - Files are ordered by the `order` key in `_pcsx2_index` (`:1780`).
  - Timestamps come from the index, falling back to host ctime/mtime (`:1809-1828`).
- **Host timestamps are not PS2 timestamps** [V]:
  - Host files are *not* stamped with PS2 dates: `CloseFileHandle` ignores its `entry` argument
    (`:2164-2171`), even though the header comment at `MemoryCardFolder.h:216` says otherwise.
  - PS2 dates live only in `_pcsx2_index` and `_pcsx2_meta*`.
- **Filtering by game** [V]:
  - Filtering is always on during emulation (`FileMcd_EmuOpen` → `SetFiltering(true)`,
    `MemoryCardFile.cpp:615`).
  - Only **top-level save directories whose name contains the filter** are loaded, plus
    `DATA-SYSTEM` and `BWNETCNF` (`AddFolder` `:452-464`, `FilterMatches` `:424`). The match is a
    case-sensitive substring match.
  - The filter is the GameDB `memcardFilters` list if one exists, otherwise the disc serial
    (`VMManager.cpp:1183`; `pcsx2/GameDatabase.cpp:44-46, 288-293`; examples in
    `bin/resources/GameIndex.yaml`).
  - The UI setting `EmuCore/McdFolderAutoManage` is not read anywhere in core
    (`pcsx2/ImGui/FullscreenUI_Settings.cpp:3888`) [V].
- **Write path and flush** [V]:
  - Writes only fill the in-memory page cache `m_cache` (`Save`, `:1023-1067`).
  - `NextFrame` (`:1069`) counts down `FramesAfterWriteUntilFlush = 2` (`MemoryCardFolder.h:248`).
    Despite the name, it is called **once per emulated second** (`sioNextFrame` from `cdvdVsync`,
    `pcsx2/CDVD/CDVD.cpp:1640-1650`).
  - Reads reset the countdown too (`SetTimeLastReadToNow`, `:1716`).
  - Then `Flush()` (`:1077-1161`) runs in this order: superblock → backup-block check (abort if a
    BIOS transaction is in progress, `:1104-1112`) → `FlushFileEntries` (creates directories,
    rewrites `_pcsx2_index` once per file) → deletions/renames → data pages written **in place**
    (`WriteToFile`, `:1509-1578`) → `fflush`.
  - **No temp file + rename, no fsync, no truncation** when a PS2 file shrinks.
- **Locking** [V/I]:
  - Every loaded save file is held open with `_wfopen_s(..., "r+b")` (`AddFile` `:623-624`,
    `common/FileSystem.cpp:975-990`).
  - [I] On Windows that denies sharing, so other processes get sharing violations.
  - Index, meta and superblock files are not held open.
  - Nothing is locked on POSIX.
- **External changes are ignored while open:** there is no watcher and no rescan. The folder is
  only re-read through `Open`/`ReIndex`/`FileMcd_Reopen` (`:215`, `:232`;
  `MemoryCardFile.cpp:633`) [V].

### 2.5 Write timing summary

| Card | Game write → OS | When is the file on disk consistent? |
|---|---|---|
| `.ps2`/`.mcd` | `fwrite`; the last chunk may stay in the C runtime buffer until the next seek or close [I] | After `FileMcd_EmuClose`, when the `0x210` checksum is written and the file closed |
| `.bin`/`.mc2` | Writes go to `<name>x`; the original is untouched | **Only after close** (convert back + delete temp) |
| Folder | ~1–2 *emulated* seconds after the last card access; **never while paused** [I] | After a successful `Flush()` or close |

**`MemcardBusy`** (`pcsx2/SIO/Sio.cpp:142-151`; set in
`pcsx2/SIO/Memcard/MemoryCardProtocol.cpp:234, 410, 435`) [V]:
- An in-process window of about 5 s after card writes.
- It blocks save states and card swaps, and makes the Qt UI warn before shutdown
  (`pcsx2-qt/MainWindow.cpp:1486-1503`).
- **It cannot be observed from outside.**

---

## 3. Game identification and metadata

- **Serial** [V]:
  - Parsed from `SYSTEM.CNF` (`BOOT2=`, or `BOOT=` for PS1) in `GetPS2ElfName`
    (`pcsx2/CDVD/CDVD.cpp:471-524`).
  - Normalised in `ExecutablePathToSerial` (`CDVD.cpp:526`): `cdrom0:\SLUS_209.46;1` becomes `SLUS-20946`.
  - Version comes from `VER=` and region from `VMODE=`.
- **CRC** [V]:
  - `s_disc_crc` is the CRC of the boot ELF (`ElfObject::GetCRC`, `CDVD.cpp:590-605`).
  - `s_current_crc` follows the ELF that is actually running (`VMManager::Internal::ELFLoadingOnCPUThread`,
    `VMManager.cpp:2903`; `UpdateELFInfo`, `:1213`).
- **Special boots** (`VMManager::UpdateDiscDetails`, `VMManager.cpp:1056-1105`) [V]:
  - **ELF boot:** the serial is the ELF filename without extension (`:1083`).
  - **BIOS boot:** the serial is the BIOS serial and the CRC is 0 (`:1090`).
  - **Unrecognised disc:** empty serial (`CDVD.cpp:552-556`).
- **Title:** from the GameDB, or the user's custom title, with fallback `"<serial> [?]"`
  (`VMManager.cpp:1111-1157`) [V].
- **GameDB** (`pcsx2/GameDatabase.{h,cpp}`, `bin/resources/GameIndex.yaml`) [V]:
  - Maps serial to name, region and `memcardFilters` (`GameDatabase.h:112`).
  - `memcardFilters` **replaces** the serial as the folder-card filter. It is used for multi-disc
    titles and games that share saves.
- **Mid-session changes:**
  - A disc swap or ELF override reopens the cards with the new serial (`VMManager.cpp:2433, 2443`).
  - An ELF change (BIOS → game, multi-ELF games) only calls `HandleELFChange` (`:1197`).
    It does **not** reopen the cards or change the serial [V].

**How RetroGameSync identifies games** (no runtime access needed):

| Source | Use |
|---|---|
| Folder-card save directory names | PS2 save directories conventionally start with a region prefix and the serial (e.g. `BASLUS-20946…`). That is the same substring PCSX2 filters on. [I: the convention comes from the PS2 ecosystem; validate against a corpus] |
| Raw `.ps2` image | Parse the PS2 memory card filesystem (superblock → FAT → root directory) to list save directories and timestamps. This is a reimplementation, not copied code (§10). |
| `GameIndex.yaml` | Reading it as **data** maps serials to titles and groups related serials via `memcardFilters`. Its license is not separately stated; it is treated as GPL repository content (§10). |
| Optional PINE | When enabled by the user: `MsgID` (serial), `MsgTitle`, `MsgUUID` (disc CRC), `MsgStatus` (`pcsx2/PINE.cpp:157-161`). For UI and diagnostics only, never as a safety signal (§5.3). |
| Wrapper launch | The wrapper knows which ISO it starts. Serial and CRC can be read from the `emulog.txt` lines `"  Serial:"` / `"  CRC:"` (`VMManager.cpp:1161-1166`). |

---

## 4. Startup and shutdown lifecycle

### 4.1 Boot (`VMManager::Initialize`, `pcsx2/VMManager.cpp`) [V]

1. `Host::OnVMStarting` (`:1380`) → disc source resolved, BIOS + NVRAM loaded, CDVD opened (`:1428-1480`).
2. `UpdateDiscDetails(true)` (`:1507`):
   - identifies the game,
   - loads the game-settings layer (`:1168`),
   - emits **`Host::OnGameChanged` (`:1174`) *before*** the cards are opened,
   - then **`FileMcd_Reopen(filter)` (`:1183`)** opens the cards.
3. SIO initialised (`:1603-1613`) → `Host::OnVMStarted` (`:1671`) → optional save state / resume
   state loaded **after** the cards are open (`:1678-1680`).

### 4.2 Shutdown (`VMManager::Shutdown`, `VMManager.cpp:1692`) [V]

1. State becomes `Stopping` (`:1696`).
2. Optional resume save state; it is compressed on a background thread (`:1705-1714`).
3. `Host::OnGameChanged` with an empty serial (`:1735`), still **before** the cards are closed.
4. **`FileMcd_EmuClose()` (`:1755`)**: folder flush, raw checksum write, `.bin`/`.mc2` conversion back.
5. `Host::OnVMDestroyed()` (`:1784`).
6. In batch mode: `MainWindow::onVMStopped` → `quit()` (`pcsx2-qt/MainWindow.cpp:2642, 2665-2669`).
   `quit()` waits until no VM is valid (`:803-821`), then the process exits.

### 4.3 Pause, crash, kill

- **Pause** only waits for the GS/VU threads and pauses audio. There is **no card flush**
  (`VMManager::SetState`, `:270-310`) [V].
- **No crash or signal handler closes the cards** [V]. The first Ctrl+C/SIGTERM requests a graceful
  exit; a second one calls `quick_exit(1)` (`pcsx2-qt/QtHost.cpp:2073-2095`).
- [I] A crash or kill therefore loses unflushed folder-card writes and stdio buffers, leaves a stale
  `0x210` checksum, and leaves an orphaned `<name>x` temp file for `.bin`/`.mc2` cards.
- That orphaned temp file is **overwritten from the stale original at the next open**
  (`MemoryCardFile.cpp:298-301`), so the whole session's saves are lost [V].

### 4.4 Save states

- Save states **do not contain card data**. They only store a per-slot "CRC" (`Sio2::DoState`,
  `pcsx2/SIO/Sio2.cpp:519-547`) [V].
- If that CRC differs on load, PCSX2 runs `AutoEject::SetAll()`: the cards are disconnected for
  about 60 vsyncs so the game re-reads them (`pcsx2/SIO/Sio.cpp:66-125`) [V].
- For folder cards the "CRC" is `m_timeLastWritten`, which is reset on every open
  (`MemoryCardFolder.cpp:192, 1664-1669`). So any state loaded after a restart force-ejects the cards [V].
- **Implication:** save states and card saves are independent timelines.
  - Syncing cards without states is consistent with PCSX2's own design.
  - Syncing states is optional and secondary, and conflict-prone (§7.4).

### 4.5 Multiple instances

- PCSX2 has **no single-instance protection** [V]: no lock files, mutexes or local servers in
  `pcsx2/`, `pcsx2-qt/` or `common/`.
- Two instances (or one instance plus a sync agent) can write the same folder card concurrently.

---

## 5. External integration surface

### 5.1 Command line (`QtHost::ParseCommandLineOptions`, `pcsx2-qt/QtHost.cpp:2186-2390`) [V]

| Option | Relevance to RetroGameSync |
|---|---|
| `-batch` | The process exits after VM shutdown. **This is the core primitive of launcher mode.** |
| `-nogui` | Implies batch and hides the main window. |
| `-gamecfg <file.ini>` | Replaces the per-game INI for this launch (`VMManager.cpp:820-824, 1489-1504`). **[R] Not available in PCSX2 2.8.2** (Phase 0 T7: "Unknown parameter", exit code 1). Exists only in newer sources. Do not rely on it. |
| `-datapath <dir>` / `-portable` | Change the whole data root. Useful for isolated test profiles. |
| `-logfile <path>` | Private log file at debug level (`VMManager.cpp:473-476`). |
| `-elf`, `-disc`, `-bios`, `-- <file>` | Boot target. |
| `-state`, `-statefile`, `-fastboot`, `-slowboot`, `-fullscreen`, `-bigpicture` | Passed through unchanged. |

**Limitations** [V]:
- The **exit code carries no meaning**: `app.exec()` returns 0 after a normal quit, and a startup
  error shows a **modal dialog** instead of exiting (`QtHost.cpp:231-236, 1705-1715`).
- `-help`/`-version`/unknown options return `EXIT_FAILURE` (`:2505-2506`). An unknown option also
  shows a modal box (`:2349`).
- There is no option to set an arbitrary `PCSX2.ini` path or override individual base settings.

### 5.2 Log file

- `<DataRoot>/logs/emulog.txt` is on by default and **truncated at every launch**
  (`VMManager::UpdateLoggingSettings`, `VMManager.cpp:493-537`) [V].
- It is **flushed after every line** (`common/Console.cpp:334`), and other processes can read it
  while PCSX2 runs (DenyWrite share mode) [V].
- Useful lines [V]:
  - `"  Serial:"`, `"  CRC:"` (`VMManager.cpp:1161-1166`)
  - `"McdSlot … [File]"` / `"[Folder]"` (`MemoryCardFile.cpp:329`, `MemoryCardFolder.cpp:182`)
  - `"FolderMcd: Writing data for slot …"` / `"FolderMcd: Done!"` / `"Aborting flush…"`
    (`MemoryCardFolder.cpp:1088, 1156, 1110`)
  - `"ReportErrorAsync:"` (`QtHost.cpp:1708`)
- **Use it for diagnostics and identification only, never as a lock.** The format is not a stable API.

### 5.3 PINE IPC (`pcsx2/PINE.{h,cpp}`) [V]

- **Disabled by default** (`EnablePINE=false`, `Pcsx2Config.cpp:1964`) and forced off in
  RetroAchievements hardcore mode (`VMManager.cpp:3226`).
- **Transport:**
  - Windows: TCP on `127.0.0.1:28011`.
  - Linux: the Unix socket `$XDG_RUNTIME_DIR/pcsx2.sock`.
  - macOS: the Unix socket `$TMPDIR/pcsx2.sock`.
  - See `PINE.cpp:276-314`.
- Accepts **one client at a time** (`:415-429`).
- **Messages:**
  - EE memory read/write
  - `MsgVersion`, `MsgSaveState`, `MsgLoadState` (fire-and-forget)
  - `MsgTitle`, `MsgID`, `MsgUUID`, `MsgGameVersion`, `MsgStatus`
- **No memory-card messages.**
- **`MsgStatus` is not a safety signal:**
  - It reports every state other than Running/Paused as `Shutdown`, including `Initializing` and
    `Stopping` (`PINE.cpp:726-747`).
  - The VM is already `Stopping` before `FileMcd_EmuClose` runs.
  - **Never** use it to decide that a card is safe to touch.
- **Design decision:** RetroGameSync must work fully without PINE. PINE is an optional enhancement
  for showing "now playing", and other tools may already be using the single connection.

### 5.4 Other signals

- Window title (localized, fragile), Discord RPC (off by default), file locks (Windows only).
- None of these are reliable enough to be the primary lifecycle signal.

---

## 6. Proposed architecture

### 6.1 Principles

1. **Never write PCSX2 card data while any PCSX2 process is running.** This is a hard rule.
2. **Never read card data for upload while any PCSX2 VM might be running.** A snapshot taken during a
   session can be stale or half-flushed.
3. **Work only at the session boundary:** pull before launch, push after exit.
4. **Atomic local apply:** write into a staging copy, verify it, then rename it into place. This is
   safe only because rule 1 guarantees no open handles.
5. **Content-addressed versions:**
   - Every uploaded unit is identified by a hash (BLAKE3/SHA-256) and keeps its history.
   - Conflicts never destroy data.
6. **Zero modifications to PCSX2** and no dependency on its source code at build time.

### 6.2 Components

```
┌────────────────────────────────────────────────────────────────────────┐
│ RetroGameSync (independent process, cross-platform)                    │
│                                                                        │
│  ┌──────────────┐   ┌───────────────────┐   ┌───────────────────────┐  │
│  │ Launcher     │   │ Process Guard     │   │ Sync Engine           │  │
│  │ (wrapper)    │──▶│ (is any PCSX2     │──▶│ - unit discovery      │  │
│  │ -batch spawn │   │  running? lock)   │   │ - 3-way compare       │  │
│  └──────────────┘   └───────────────────┘   │ - conflict policy     │  │
│         │                    ▲              │ - history/versioning  │  │
│         ▼                    │              └──────────┬────────────┘  │
│  ┌─────────────────────────────────────┐               │               │
│  │ PCSX2 Adapter (emulator plugin)     │◀──────────────┘               │
│  │ - DataRoot/INI resolver             │   ┌───────────────────────┐   │
│  │ - card type detection               │   │ Storage Backend API   │   │
│  │ - unit extractor (raw/folder)       │   │ (S3/WebDAV/own server │   │
│  │ - validators (superblock, YAML)     │   │  /local dir; E2E enc.)│   │
│  │ - game identifier (serial/title)    │   └───────────────────────┘   │
│  │ - optional PINE client              │                               │
│  └─────────────────────────────────────┘                               │
│  Local state DB: per-unit {base_hash, remote_rev, last_sync, device}   │
└────────────────────────────────────────────────────────────────────────┘
```

- The **emulator adapter** interface keeps everything emulator-specific behind one boundary:
  - `discoverUnits()`, `isSafeToTouch()`, `extract(unit)`, `apply(unit, blob)`,
    `validate(blob)`, `identify(unit)`.
  - Later emulators (DuckStation, Dolphin, …) add their own adapters.
- The **storage backend** stores immutable blobs plus a small per-unit manifest (head revision,
  parent revision, device id, timestamp, game id). A compare-and-swap on the manifest gives
  optimistic concurrency between devices.

### 6.3 Sync units

| Card type | Unit | Contents | Rationale |
|---|---|---|---|
| Folder card | **One top-level save directory** | All data files **plus** `_pcsx2_index`, `_pcsx2_meta/`, `_pcsx2_meta_directory`; **excluding** `_pcsx2_deleted_*` (tombstones; record as a deletion) and `*.invalid.bak` | Order and PS2 timestamps live in `_pcsx2_index` (`MemoryCardFolder.cpp:1780-1828`). Copying data without it corrupts the metadata [V]. |
| Folder card | Card skeleton | `_pcsx2_superblock` | Needed to create a new card on another device; synced once, rarely changes. |
| Raw `.ps2`/`.mcd`/PS1 | **Whole image file** | Entire file | PCSX2 keeps a checksum in the image (`0x210`), and the FAT is inside. Per-save merge needs a PS2 FS implementation → later phase. |
| `.bin`/`.mc2` | Whole file | Only when `<name>x` does **not** exist | A present `<name>x` means an unclean shutdown and is newer than the original (§4.3). |

**Why per-directory for folder cards:** different games' saves are independent units, so playing
game A on PC 1 and game B on PC 2 never conflicts. This is also how PCSX2 itself scopes what a game
sees (filtering, §2.4).

### 6.4 Operating modes

**Mode A — Launcher wrapper (recommended default)**

1. The user starts a game through RetroGameSync (CLI, GUI, or a front-end such as a game library
   app calling `rgs launch <iso>`).
2. **Guard:** check that no PCSX2 process is running. If one is, refuse or wait.
3. **Pre-launch pull:** resolve which card(s) the game will use (§2.2) → fetch remote heads →
   three-way compare → apply non-conflicting changes atomically.
4. Launch `pcsx2-qt -batch [-logfile <private>] -- <iso>` and hold a RetroGameSync session lock so
   watcher mode on the same machine stays idle.
5. Wait for the process to exit. That guarantees `FileMcd_EmuClose` has run
   (`VMManager.cpp:1755` before `OnVMDestroyed :1784`; process exit only after `MainWindow::quit`).
6. **Post-exit checks:**
   - look for orphaned `<name>x` files and `_pcsx2_index.invalid.bak`,
   - look for `"Aborting flush"` or `ReportErrorAsync` lines in the private log,
   - validate the units (§6.6).
7. **Push** the changed units and update the manifests (CAS). On rejection, run the conflict policy.
8. Watchdog: if the process is alive but no VM ever started (a startup error dialog), notify the user;
   never kill PCSX2 automatically.

**Mode B — Passive watcher (for users who launch PCSX2 directly)**

- Poll the process list, optionally helped by filesystem watchers.
- When the last PCSX2 process exits → wait a short settle time → validate → push.
- Before PCSX2 starts we cannot intercept it. So pulls happen:
  - eagerly, whenever no PCSX2 is running (on login, on a timer, on a remote-change notification),
  - and the UI shows "last pulled at …".
- Weaker than Mode A: if the user starts PCSX2 before a pull finishes, the session runs on old data.
  Mitigation: the guard aborts an in-progress apply if PCSX2 appears, and staging + rename keeps
  every apply atomic.

**Mode C — In-session sync of unrelated saves (future, opt-in, folder cards only)**

- Save directories that are *not* loaded by the current filter are not opened by PCSX2 (§2.4).
- Applying remote changes to them during a session is technically possible.
- Risk: the running game creates a directory with the same name (§8 R9).
- Deferred. Not worth the complexity in v1.

### 6.5 Change detection and conflicts

- **Change detection:**
  - Per unit, store `base_hash` (the content at the last successful sync).
  - Local change: `local_hash ≠ base_hash`.
  - Remote change: `remote_head ≠ base_rev`.
  - Never use mtime: raw cards change mtime on every close (§2.3), and folder-card host times are
    flush times (§2.4).
- **Raw-card normalisation:**
  - The bytes at `0x210-0x217` (PCSX2 checksum) may be excluded from the *comparison* hash,
    but are always included in the stored blob.
  - [I: decide after testing whether they change without a real save.]
- **Three-way outcome:**
  - Only local changed → push.
  - Only remote changed → pull.
  - Both changed → **conflict**.
- **Conflict policy (v1): keep both, never merge bytes.**
  - The remote version is stored in history.
  - The UI offers "keep this device" / "take remote" / "keep both".
  - **Folder card:** "keep both" exports the other version as an extra card directory, e.g.
    `RetroGameSync-Conflict-<date>.ps2/<savedir>`, so the user can copy it in the PS2 BIOS browser.
    PS2 save directory names are fixed by the game, so two versions cannot coexist on one card.
  - **Raw card:** "keep both" stores the other image as `<name>.conflict-<device>-<date>.ps2`.
- **Optional auto-resolution:**
  - Configurable "newest PS2 timestamp wins" for folder units, using `timeModified` from
    `_pcsx2_index`. Off by default, because PS2 clocks are user-settable and are treated as UTC
    by PCSX2 (`MemoryCardFolder.cpp:67, 87`).
- **Deletions:**
  - A missing unit locally is a deletion **only** if it was present at base. It is propagated as a
    tombstone and is recoverable from history.
  - `_pcsx2_deleted_*` files indicate PCSX2-side deletions.

### 6.6 Validation before push and apply

| Check | Source |
|---|---|
| PS2 raw image: magic `"Sony PS2 Memory Card Format"` at offset 0, size in the allowed set | `superblock.magic` at 0x00 (`MemoryCardFolder.h:19-21`); same string checked in `MemoryCardFile.cpp:877`; sizes per §2.1 |
| Folder card: `_pcsx2_superblock` is 8 KiB and formatted (`raw[0x16] == 0x6F`) | `FolderMemoryCard::IsFormatted`, `MemoryCardFolder.cpp:133` |
| `_pcsx2_index` parses as YAML, every listed file exists | `MemoryCardFolder.cpp:1277-1321` |
| No `*.binx`/`*.mc2x` orphan, no fresh `_pcsx2_index.invalid.bak` | `MemoryCardFile.cpp:298-309`, `MemoryCardFolder.cpp:1735` |
| Card capacity: total synced folder content fits 8 MB, otherwise PCSX2 silently hides directories ("Memory Card is full") | `AddFolder :495-499`, `AddFile :568-572` |
| Name portability: case collisions, characters PCSX2 sanitises | `CleanMemcardFilename`, `MemoryCardFolder.cpp:2211` |

A unit that fails validation is quarantined (kept locally and in history, never pushed as head).
The user is notified.

### 6.7 Process guard

- Detect all running PCSX2 executables (`pcsx2-qt`, `pcsx2`, the AppImage and Flatpak variants) by
  process name and path.
- On Windows, an additional **cheap probe**: opening a raw card for writing fails while PCSX2 holds
  it (DenyWrite).
- Hold an OS-level lock (named mutex or lock file) for the RetroGameSync session, so only one
  RetroGameSync instance syncs a data root at a time.

---

## 7. Race conditions, corruption risks, compatibility issues

### 7.1 Race conditions

| # | Scenario | Effect | Mitigation |
|---|---|---|---|
| R1 | External write to a raw card while open (POSIX: no lock) | Overwritten by later PCSX2 writes; stale `m_chksum` written to `0x210` at close (`MemoryCardFile.cpp:355`) | Rule 1 (no writes while running) |
| R2 | Atomic rename-replace of a held file on POSIX | PCSX2 keeps writing to the unlinked inode, so the session's data is lost [I] | Rule 1 |
| R3 | External change to a loaded folder-card save | In-RAM FAT and sizes mismatch the host file; game sees corrupted data; later in-place flush mixes old and new data [I] | Rule 1 |
| R4 | Snapshot during a save | Raw: partially written image; folder: `_pcsx2_index` written before the data pages (`Flush` order `:1077-1161`) | Snapshot only after process exit |
| R5 | Treat "paused" as idle | Folder card not flushed while paused (§4.3) | Never sync during a session |
| R6 | Treat PINE `Shutdown` as closed | It is reported during `Stopping`, before `FileMcd_EmuClose` (`PINE.cpp:726-747`, `VMManager.cpp:1696/1755`) | Process exit only |
| R7 | Treat `OnGameChanged`/log "game changed" as boundary | Emitted *before* cards open and close (`VMManager.cpp:1174/1183`, `:1735/1755`) | Process exit only |
| R8 | Pull while the user starts PCSX2 directly (Mode B) | Session runs on pre-pull data, or a half-applied unit | Staging + rename per unit; abort when PCSX2 appears; post-session conflict detection catches divergence |
| R9 | Two devices play the same game offline | Divergent heads | Three-way merge → conflict → keep both |
| R10 | Two PCSX2 instances on one machine | No PCSX2 lock (§4.5); folder cards corrupted | Out of our control; warn the user if more than one PCSX2 process is detected |

### 7.2 Corruption risks inherent to PCSX2's on-disk behaviour

- **Non-atomic writes** of `_pcsx2_superblock` (`"wb"`), `_pcsx2_index` (`"w"`, rewritten once per
  file per flush) and data pages (in place), with no fsync anywhere (`MemoryCardFolder.cpp:57-63,
  1204-1213, 1509-1578, 2198`) [V].
  - A crash or power loss can leave a truncated superblock (card looks unformatted) or broken YAML
    (`AttemptToRecreateIndexFile` guesses the order, "may not work for all games", `:1728-1736`).
  - **Our history is the safety net**: never push an invalid unit, and offer a restore.
- **`SaveYAMLToFile` does not null-check the FILE\*** (`MemoryCardFolder.cpp:57-63`) [V].
  - [I] If another process holds `_pcsx2_index` (an antivirus, a cloud client, or a sync tool reading
    it) at the moment of the flush, PCSX2 may crash.
  - **This also applies to cloud-sync clients like OneDrive or Dropbox placed over the memcards
    folder.** RetroGameSync should advise against that and must not hold handles itself during sessions.
    (On the development machine OneDrive is disabled; the folder name `OneDrive\Dokumente` is only a
    leftover path and carries no active sync client.)
- **No truncation when a PS2 file shrinks** (no truncate call in `MemoryCardFolder.cpp`) [V].
  - [I] Stale trailing bytes stay in the host file, and the next load sees the old, longer length.
  - Upstream-relevant. Our validators can't detect it reliably, so we only document it.
- **Aborted flush on close discards the cache** (`Close` clears `m_cache` after the `Flush` abort,
  `:196-213`, `:1104-1112`) [V]. Shutting down mid-save loses that save. Detect it via the
  `"Aborting flush"` log line (Mode A) and warn.
- **`.bin`/`.mc2` orphan overwrite** at the next open (§4.3) [V]. On detection, RetroGameSync must
  **not** launch PCSX2 until the user decides. It offers to recover by converting `<name>x` back
  (ECC strip — reimplemented from the public-domain mymc algorithm referenced at
  `MemoryCardFile.cpp:39-43`).

### 7.3 Compatibility issues

- **Case sensitivity:**
  - PS2 names and PCSX2's filter match are case-sensitive (`FilterMatches :424`).
  - Windows and macOS file systems default to case-insensitive.
  - Two save directories or files that differ only by case collide when synced between Linux and
    Windows.
  - Detect this before apply and treat it as a conflict.
- **Name sanitisation:**
  - `CleanMemcardFilename` (`:2211`) maps `\ % : | " < >` and trailing `.`/space to `_`.
  - The original name survives only in `_pcsx2_meta*`, which is one more reason to sync those files.
- **Timezones:** PS2 dates are converted with `_mkgmtime`/`timegm`, i.e. treated as UTC
  (`MemoryCardFolder.cpp:67, 87`). [I] Real PS2 consoles store JST. Display "PS2 time" as-is; never
  use it for authoritative ordering.
- **Mixed card types across devices:** device 1 may use a folder card and device 2 a raw card for the
  same slot. v1 requires the same card type per synced card ("card profile"). Converting between the
  two (raw ↔ folder) needs a PS2 FS implementation → roadmap.
- **Per-game card overrides:** `gamesettings/<SERIAL>_<CRC>.ini` may point a game to a different card
  file. The resolver must honour it (§2.2), and the card *name* must be stable across devices
  (mapping table in RetroGameSync config).
- **Different memcard filters across PCSX2 versions:** `GameIndex.yaml` changes between releases.
  Unit identity must be the **save directory name**, not the derived game id.
- **Path differences:** different data roots, portable installs, Flatpak sandbox paths. Store
  card-relative paths only.
- **PCSX2 version drift:** the line references here describe one snapshot. Each PCSX2 release needs
  a compatibility test run (§11).

### 7.4 Synchronization conflicts specific to emulation

- **Save states vs. card saves:** a state loaded on device 2 contains game RAM from device 1's
  timeline, but the card is the synced one. PCSX2 handles the mismatch with auto-eject only
  (`Sio2.cpp:519-547`). Recommendation: **do not sync save states in v1**. If added later, sync them
  as a separate, opt-in "per-device" category, and never as part of card conflict resolution.
- **Resume states** (`<serial> (<CRC>).resume.p2s`, `VMManager.cpp:1895-1911`) are written
  asynchronously after VM stop (`:1705-1714`). Not synced in v1.
- **Shared-save games:** several serials (e.g. multi-disc titles, `memcardFilters`) share one save
  directory. Per-directory units handle this naturally.

---

## 8. Upstream observations (not ours to fix; may be reported to PCSX2)

These behaviours were found while reading the code. They need runtime confirmation before any report.

1. **`FileMcd_ReIndex` returns `-1` for "not re-indexed", which converts to `true`** in
   `_mcd::ReIndex` (`pcsx2/SIO/Sio.h:87-89`, `MemoryCardFile.cpp:817-835`). As a result,
   `sioSetGameSerial` (`Sio.cpp:26-34`) auto-ejects nearly every slot on each reopen. Slot 0 of a
   re-indexed folder card returns `0` and is *not* ejected.
2. `SaveYAMLToFile` has no null check (§7.2).
3. A PS2 file that shrinks is not truncated on the host (§7.2).
4. `FileAccessHelper::CloseFileHandle` ignores the timestamp argument, which contradicts
   `MemoryCardFolder.h:216`.
5. `EmuCore/McdFolderAutoManage` is shown in the UI but not read in core (§2.4).

---

## 9. Data and privacy

- Save data is user content. Encrypt it end-to-end before upload, with a key derived on the client.
  The storage backend sees only ciphertext plus a minimal manifest.
- Collect no telemetry by default. Device ids are random UUIDs.

---

## 10. Licensing

**Facts** [V]:
- `COPYING.GPLv3` is at the repository root.
- All memory-card and PINE sources carry `SPDX-License-Identifier: GPL-3.0+`
  (`pcsx2/SIO/Memcard/*.{h,cpp}`, `pcsx2/PINE.{h,cpp}`).
- The ECC routine in `MemoryCardFile.cpp:39-43` is noted as ported from mymc (public domain).
- `bin/resources/GameIndex.yaml` has no separate license header.
- The PINE header points to an external reference implementation (`pcsx2/PINE.h:4-5`). Its license
  is not stated in this repository.

**Implications** (common interpretation, not legal advice):

| Approach | Effect |
|---|---|
| Run PCSX2 as a separate process, pass CLI arguments, read its log | Arm's-length use. No license obligation for RetroGameSync. |
| Read and write the card **file formats** with our own code, written from this document and public format descriptions | Interoperability reimplementation. RetroGameSync's own license is unaffected. Recommend a documented clean-room process: spec written from analysis, implementation written from the spec. |
| Speak the PINE wire protocol with our own client | Interoperability. Check the license of the external PINE reference before copying any client code. |
| Copy or translate PCSX2 code (e.g. `FolderMemoryCard`, `ConvertNoECCtoRAW`) | The derived parts become GPL-3.0-or-later, so RetroGameSync would have to be GPLv3-compatible as a whole. |
| Ship or derive data from `GameIndex.yaml` | Treat as GPL-licensed content. Either load it at runtime from the user's PCSX2 install (preferred), or license RetroGameSync under GPLv3. |
| Names and trademarks | Use "compatible with PCSX2"; no PCSX2 logo, no implied endorsement. "PlayStation"/"PS2" only descriptively. |

**Recommendation:**
- **Decided (project brief, 2026-12-05): RetroGameSync is licensed AGPL-3.0-or-later.**
- GPLv3 §13 and AGPLv3 §13 explicitly allow combining GPLv3 and AGPLv3 code. So GPL-3.0+ PCSX2 code
  could legally be combined with RetroGameSync. The GPL-3.0+ parts would keep their own license.
- Project policy is still to **reimplement** formats rather than copy code:
  - it keeps the adapter independent of PCSX2 internals,
  - and it avoids mixed-license files.
- Any copied third-party code requires a license review first and an entry in the dependency/license
  register (`docs/dependencies.md`, planned).

---

## 11. Verification plan (before implementation)

These runtime experiments turn the [I] items into facts. Use a throwaway `-datapath` profile and a
homebrew or owned game.

1. **Mode A end-to-end:** `-batch` exits after an in-game save and quit; card contents are complete
   after exit (raw, folder, `.bin`).
2. **Raw-card checksum:** does `0x210-0x217` change on boot→quit *without* saving? Does the file mtime
   change?
3. **Folder flush latency:** save, then pause immediately. Confirm that nothing is on disk until
   unpause plus about 2 s, or until quit.
4. **Windows sharing:** can an external process read a loaded folder-card save file during a session?
   Can it read or rename a raw card?
5. **Kill test:** terminate the process mid-save. Inspect the raw image, the folder card and the
   `.binx` orphan. Confirm the overwrite-on-next-open behaviour.
6. **Startup failure in `-batch`:** missing BIOS or bad ISO. Does the process stay open? What exit code?
7. **`-gamecfg` slot override:** does `[MemoryCards] Slot1_Filename=sub/x.ps2` in a launch-specific
   INI take effect?
8. **Per-directory transplant:** copy a save directory (with sidecars) between two folder cards on
   Windows and Linux. Verify the save loads and the timestamps are preserved.
9. **Case-collision behaviour** on NTFS vs. ext4.
10. Repeat steps 1–3 for each new PCSX2 release (compatibility matrix).

---

## 12. Roadmap sketch

| Phase | Scope |
|---|---|
| 0 (now) | This analysis; verification plan §11 |
| 1 | PCSX2 adapter (resolver, unit extraction, validators), Mode A launcher, local folder as backend, whole-image raw sync, per-directory folder sync, history, keep-both conflicts |
| 2 | Mode B watcher, remote backends, end-to-end encryption, desktop UI |
| 3 | PS2 memory card filesystem reader (raw-card save listing, per-save view), raw↔folder conversion |
| 4 | Further emulator adapters |
