# Phase 0 — Runtime validation results

Plan: [`../plan-phase0-phase1.md`](../plan-phase0-phase1.md) §3
PCSX2 under test: 2.8.2.0 (`C:\Program Files\PCSX2\pcsx2-qt.exe`)
Harness: `tools/phase0/`

Status: **in progress.**
- BIOS: SCPH-70004 v12 PAL. A copy sits in `C:\RGS-Test\bios`; the original stays in the user's data
  root.
- Test title: Syberia II (CHD, `D:\RetroGames\PlayStation 2`, read-only).

| ID | Status | Verdict | Design consequence |
|---|---|---|---|
| T0 | done (2 attempts) | [R] isolation works once `SettingsVersion` is seeded | The seeded INI needs `[UI] SettingsVersion = 1`. PCSX2 rewrites the base INI on exit |
| T1 | done for raw (slot 1) and folder (slot 1); `.bin` open | [R] Mode A works | Process exit is a reliable "cards on disk" signal |
| T2 | partly done | [R] mtime changes without content; data writes always change `0x210` as well | Full-image SHA-256 for change detection |
| T3 | done | [R] no flush while paused; flush ~1–3.5 s after the last access | Never snapshot during a session, even when paused |
| T4 | done | [R] save files locked; index and superblock not locked; raw card DenyWrite | Rule 1 (no touching while running) is mandatory |
| T5 | done (folder, raw, `.bin`) | [R] folder: unflushed save lost, card consistent; raw: survived; `.bin`: orphan overwritten at the next start, recoverable from a backup | Crash-recovery feature confirmed feasible (orphan = valid `.ps2`) |
| T6 | done | [R] VM start-up failures exit fast with code 0; argument/settings rejection gives a modal dialog + code 1 | Mode A must parse the log and must not trust exit code 0 |
| T7 | done | [R] `-gamecfg` is not supported by 2.8.2 | No per-launch redirect; sync in place at the session boundary |
| T8 | done | [R] save directory transfer works with and without `_pcsx2_index` | Per-directory unit confirmed; always include the index |
| T9 | not run | — | — |
| T10 | not run | — | — |
| T11 | not run | — | — |
| T12 | done | [R] the clone is newer than 2.8.2 (`-gamecfg`); all other tested behaviour matches | Phase 0 results take precedence over AP line references |

## T0 — Isolation of the test profile

**Run:** 2026-12-05, PCSX2 2.8.2, slot 1 raw `.ps2` (auto-created), slot 2 folder card (empty
superblock). BIOS boot with `-batch -datapath … -logfile … -bios`.

### Attempt 1 (`run-20261205-213155`)

- **Observation:** the seeded INI had no `[UI] SettingsVersion`. PCSX2 showed the modal "Settings failed
  to load, or are the incorrect version … reset all settings?" dialog.
- **Answering "No":** the process exited with **exit code 1** after 33 s and left the INI unchanged.
- **Source:** `pcsx2-qt/QtHost.cpp:1374-1382`; `VMManager::Internal::CheckSettingsVersion`,
  `pcsx2/VMManager.cpp:552-558`; `SETTINGS_VERSION = 1`, `:153`.
  - The user's real INI also has `SettingsVersion = 1`, so the binary matches the source here.
- **Verdict:** [R]. A wrapper that seeds or replaces an INI must write `SettingsVersion`. Otherwise a
  blocking dialog appears even with `-batch`.
- **Side result:** a start-up rejection exits with code 1. This is the first non-zero exit code
  observed (AP §5.1 assumed 0 everywhere; the "help/version/unknown option → `EXIT_FAILURE`" path is
  the same `return false`).

### Attempt 2 (`run-20261205-213328`)

- **Session:** no wizard and no dialog. The BIOS menu appeared directly. The user formatted slot 1 and
  quit normally.
- **Exit:** exit code **0**, 79.7 s. The process ended on its own after VM shutdown in `-batch`
  mode: [R] for AP §4.2 step 6.
- **Log:**
  - `Serial: 20040614-100914` and `CRC: 00000000` for the BIOS boot. The BIOS serial is used as the
    filter: [R] for AP §3 ("BIOS boot → BIOS serial, CRC 0").
  - `Creating new 8MB memory card` → `McdSlot 0 [File]: RgsSlot1.ps2 [8 MB, UNFORMATTED]`: [R] the
    auto-create is confirmed.
  - `McdSlot 1: [Folder] …RgsSlot2-Folder.ps2`.
  - During formatting: `(FileMcd) Warning: checksum sector overwritten. (0)` twice. Formatting writes
    page 1, where PCSX2 keeps its checksum at `0x210` (`MemoryCardFile.cpp:476-479`, `:335`). Relevant
    for T2.
  - OSD `Memory Card 'RgsSlot1.ps2' wurde gespeichert.` was logged: [R] OSD messages go to the log.
- **Files:**
  - `RgsSlot1.ps2` now starts with `Sony PS2 Memory Card Format`.
  - The folder card's `_pcsx2_superblock` stayed at 0 bytes. Slot 2 was not formatted in this session,
    so a follow-up is needed before T1.
  - `inis/PCSX2.ini` grew from 293 to 1612 bytes: **PCSX2 writes its full settings back to the base
    INI on exit.** [R] A wrapper must not assume its seeded INI stays unchanged.
  - New files: `inis/playtime.dat` and the shader cache under `cache/`.
- **User data root:** changes were found, but **none were caused by the test**.
  - All of them are timestamped 21:32:41–42 UTC, which is **before** the first test launch
    (21:32:47 UTC).
  - They match the user closing their own PCSX2 instance (PID 21608) just before. Affected:
    `PCSX2.ini`, `playtime.dat`, `emulog.txt`, the `.NVM` of the BIOS in use, `Mcd001.ps2`,
    `Mcd002.ps2`.
  - Nothing in the user root changed after 21:32:47 UTC.
  - **Incidental [R]:** closing PCSX2 rewrote both of the user's raw cards (new mtime). This is
    consistent with the `0x210` checksum write on close (AP §2.3), but the content change is
    unverified because no hashes were taken of user data.
- **Harness guard:** the first launch attempt was correctly refused while the user's own PCSX2 was
  running.

### Follow-up session: format slot 2 (`sessions\20261205-213536`)

- **Run:** BIOS boot; the user formatted the folder card in slot 2 and quit. Exit code 0, 37.9 s.
- **Folder card:** `_pcsx2_superblock` grew from 0 to 8192 bytes.
- **Log timing:**
  - OSD `Memory Card 'RgsSlot2-Folder.ps2' wurde gespeichert.` at 26.68 s.
  - `FolderMcd: Writing data for slot 1 to file system...` at 28.96 s, then `Done! Took 0,74 ms`.
  - **[R]** The OSD "saved" message comes about 2.3 s *before* the data reaches the host file system.
    The flush is delayed (AP §2.4: `FramesAfterWriteUntilFlush = 2`, ticked once per emulated
    second). T3 still has to check the pause case.
- **Raw card `RgsSlot1.ps2`** was not written in this session.
  - **[R]** The manifest diff is `MtimeOnly`: the content is byte-identical, the mtime is new.
  - The close-time checksum write (`MemoryCardFile.cpp:355-356`) rewrites the file even without a save.
  - This answers the first half of T2: **an mtime change alone is not a change signal.**

## T1a — Mode A with a raw card (`sessions\20261205-*` Syberia II, slot 1)

- **Run:** Syberia II (`SLES-52831`, CRC `14B75414`, booted from CHD). The user saved once to slot 1
  and quit. Exit code 0, 78.6 s.
- **Log:** the save appears as OSD `Memory Card 'RgsSlot1.ps2' wurde gespeichert.` at 63.65 s.
- **Result:**
  - Manifest diff: `RgsSlot1.ps2` → `ContentChanged`.
  - No orphan files.
  - The process exited on its own.
- **Verdict:** [R] Mode A works for raw cards: process exit → card on disk contains the new save.
- **Limitation:** no byte-level copy was kept before this session. The harness now keeps
  `memcards-before\` per session, and `Compare-CardBytes.ps1` diffs it.

## Finding F1 — folder card is opened with an empty game filter on the first boot of a process

- **Observed [R] in 2.8.2:** the log says `FolderMcd: Indexing slot 1 with filter "".`, although the
  serial is `SLES-52831`. Syberia II has no `memcardFilters` in `GameIndex.yaml:21696`, so the serial
  should have been the filter (`VMManager.cpp:1134, 1183`).
- **Cause, from source [V]:**
  1. `FileMcd_Reopen` (`MemoryCardFile.cpp:633-640`) calls `sioSetGameSerial` (`Sio.cpp:26-34`).
  2. `sioSetGameSerial` walks `mcds[port][slot]` and calls `_mcd::ReIndex` → `FileMcd_ReIndex(port, slot, …)`.
  3. The `port`/`slot` fields of the global `_mcd mcds[2][4]` (`Sio.cpp:15`) are only assigned in
     `Sio0::Initialize` / `Sio2::Initialize` (`Sio0.cpp:40-41`, `Sio2.cpp:65-66`).
  4. During boot those run **after** `UpdateDiscDetails` (`VMManager.cpp:1507` vs. `:1603-1613`).
  5. So on the first VM of a process all eight calls go to combined slot 0, which is the raw card.
     `FileMcd_ReIndex` returns -1 without touching the folder aggregator, and its `m_lastKnownFilter`
     stays empty (`MemoryCardFolder.cpp:2384-2395`, `:2307-2312`).
  6. With filtering on and an empty filter, `AddFolder` loads only `DATA-SYSTEM` / `BWNETCNF` directories
     (`MemoryCardFolder.cpp:452-463`, `FilterMatches` `:424`).
- **Implication [I], to be tested (T1b/T8):**
  - On the first boot of every PCSX2 process the game may **not see its own existing saves on a
    folder card**. Mode A always starts a fresh process, so this is the first boot every time.
  - If the game then writes a save directory with the same name, the flush writes into the existing
    host directory in place (AP §7.1/R3, §6.4 Mode C risk).
  - **This would be a data-integrity risk independent of RetroGameSync.** It must be confirmed before
    any upstream report (brief §14).
- **Possibly mitigating:** a second boot within the same process should filter correctly, because
  `mcds` is initialised by then. Not tested.

### F1 refinement — which slots are affected (`run-20261205-214154`)

- **Setup:** a new profile with the **folder card in slot 1** and a raw card in slot 2.
- **Log [R]:** `FolderMcd: Indexing slot 0 with filter "SLES-52831".`, i.e. correct on the first
  boot of the process.
- **Why:** with uninitialised `mcds`, every `ReIndex` call hits combined slot 0. When slot 0 is a
  folder card, `FolderMemoryCardAggregator::ReIndex` stores the serial in the **shared**
  `m_lastKnownFilter` (`MemoryCardFolder.cpp:2384-2395`), and every folder card opened afterwards uses
  it (`:2307-2312`).
- **Affected configuration (updated):** F1 only occurs when **slot 1 is not a folder card**, while
  slot 2 or a multitap slot is a folder card, on the first VM boot of a process.
  - Most users have slot 1 as their main card, so the impact is narrower than first assumed.
  - Games that save to slot 2 would see their saves hidden on first boot [I].
  - Syberia II only uses slot 1, so it cannot demonstrate this in-game.
  - Still not reportable upstream without an in-game reproduction.

## T1b — Mode A with a folder card in slot 1

- **Session 1** (save): Syberia II; the user saved once. Exit code 0, 201 s.
  - Timing: OSD "gespeichert" at 191.12 s → `FolderMcd: Writing data…` at 194.64 s →
    `Done! Took 132,33 ms`. The delay from OSD message to host write is **3.5 s** (2.3–2.5 s in the
    BIOS sessions).
  - On disk [R]: `RgsSlot1-Folder.ps2\BESLES-52831syberia2\` with `BESLES-52831syberia2` (256 B),
    `icon.sys`, `list.ico`, `copy.ico`, `del.ico`, `save000.sav` (64 KiB) and `_pcsx2_index`.
    - No `_pcsx2_meta*` files, as expected for standard entries (AP §2.4).
    - The save directory name follows the region-prefix + serial convention (`BE` + `SLES-52831` +
      suffix). [R] for AP §3 "folder save directory names".
  - `_pcsx2_index` is flow-style YAML, as documented:
    `{$ROOT: {timeCreated, timeModified}, <file>: {order, timeCreated, timeModified}, …}`. The
    `order` values 1–6 match the creation order.
- **Session 2** (fresh process, load only): the save is listed in the game's load screen
  ("05.12.2026 22:46"), as the user confirmed with a screenshot.
  - The manifest diff of this load-only session shows **no change at all** to the folder card's host
    files and no `FolderMcd: Writing` line. The only memcard change is `RgsSlot2.ps2` → `MtimeOnly`
    (the raw card's close-time rewrite).
  - [R] Reading a folder card does not touch its host files.
- **Verdict:** [R] Mode A works for folder cards in slot 1: the save survives the process boundary
  and is visible to the game on the next first boot.

## T2 — raw card checksum area (partial)

- **Load/no-save session** (`run-20261205-213328`, BIOS session after formatting slot 2):
  `RgsSlot1.ps2` → `MtimeOnly`.
- **Session with a game write** (`run-20261205-213328`, second Syberia II session; the game wrote at
  94.7 s):
  - 68,432 bytes changed in 138 pages, 8 of them in `0x210–0x217`.
  - So whenever data changes, the PCSX2 checksum changes too.
  - [R] so far no case was observed where *only* `0x210–0x217` changed. Whether that can happen
    (e.g. after an aborted write) stays open.
- **Design consequence:**
  - Use the plain SHA-256 of the full image for change detection.
  - Mtime-only changes are filtered out by the hash.
  - The `0x210` exclusion is kept as a diagnostic, not as the primary hash.

## T3 — folder-card flush latency and pause (`run-20261205-214154`, 4th session)

| Event (log time) | Note |
|---|---|
| Save 1: OSD "gespeichert" 69.68 s → `FolderMcd: Writing` 71.57 s → `Done` 71.60 s | Flush 1.9 s after the OSD message |
| Pause 75.31 s | After the flush, so not a pause case |
| Save 2: OSD "gespeichert" 139.65 s → **pause 140.58 s** (0.93 s later) | |
| Paused 140.58 → 169.43 s (≈29 s): **no `FolderMcd` line, no watcher event** | [R] **nothing is flushed while paused** |
| Resume 169.43 s → `FolderMcd: Writing` 170.67 s → `Done` 170.70 s | Flush 1.2 s after resume |

**Verdict:** [R] AP §2.5 is confirmed.
- A paused VM can hold acknowledged ("gespeichert") saves in RAM indefinitely.
- "Paused" must never be treated as safe for a snapshot.

**Watcher evidence [R]:**
- During the session, `FileSystemWatcher` reported only the four `_pcsx2_index` rewrites per flush
  (one per file, as AP §2.4 says).
- `save000.sav` produced **no change event while PCSX2 held it open**. Its event arrived only at
  process exit (21:52:50.598Z), even though the manifest shows its mtime as 21:52:13.765Z, the time
  of the write.
- **Consequence:** file-system notifications cannot detect save writes during a session on Windows.
  Mode B must rely on process exit plus content hashes, not on watcher events (AP §6.4).

## T4 — Windows sharing during a session (VM paused, folder card in slot 1, raw card in slot 2)

| File | Read | Write | Rename |
|---|---|---|---|
| Folder card: loaded save files (`save000.sav`, `icon.sys`) | denied `0x80070020` | denied | denied |
| Folder card: save directory `BESLES-52831syberia2` | — | — | denied (access denied) |
| Folder card: `_pcsx2_index` | allowed | **allowed** | **allowed** |
| Folder card: `_pcsx2_superblock` | allowed | **allowed** | **allowed** |
| Raw card `RgsSlot2.ps2` | allowed | denied `0x80070020` | denied |

**Verdict:** [R] the locking matches the source analysis.
- Loaded save files are held with `_wfopen_s` (no sharing) (`AddFile`, `MemoryCardFolder.cpp:623-624`).
- Raw cards are held with DenyWrite (`MemoryCardFile.cpp:309`).
- **Index and superblock files are not protected while PCSX2 runs.**
  - An external writer could silently replace them.
  - An external reader (or the rename probe) could cause the null-`FILE*` problem in
    `SaveYAMLToFile` (AP §7.2) if it overlaps a flush. The probe did not overlap a flush. That case
    stays [I].
  - This reinforces rule 1 of AP §6.1: never touch card files while any PCSX2 process runs.
- The probe renamed and restored both files (watcher events 21:50:54/21:51:00). PCSX2 kept working,
  and the next flush rewrote `_pcsx2_index` normally.

## T5 — crash / hard kill

**Method:**
- `tools/phase0/Invoke-KillOnSave.ps1` tails the session log.
- On the first `MemoryCardSave` OSD line it waits `-DelayMs` and then calls `Stop-Process -Force`.
- It only kills the PCSX2 process whose command line contains the test `RunDir`.
- The harness records exit code **-1** for a killed process (normal exit: 0).

### T5a — folder card (slot 1), kill ≈1.0 s after the OSD "gespeichert"

- **Log:** OSD at 72.43 s; killed at 22:54:44.842, i.e. 0.98 s after detection. **No
  `FolderMcd: Writing` line.**
- **Manifest diff:** **no change** to any folder-card file.
- **Verdict:** [R]
  - The acknowledged save is **lost**.
  - The on-disk card stays **consistent** at the previous state (byte-identical), because the flush
    never started.
  - This confirms AP §4.3 for the "kill before flush" window. A kill *during* a flush (in-place
    writes) was not hit and remains [I].

### T5b — raw `.ps2` card (slot 1), kill ≈1.0 s after the OSD message

- **Log:** OSD at 72.03 s; killed 1.02 s after detection.
- **Byte diff:** 38 bytes in 4 pages (84, 346, 348, 16372). **`0x210–0x217` unchanged**: the
  checksum is not written on a kill, as expected from `MemoryCardFile.cpp:355-356`.
- **Next boot (normal):** the game lists the save "05.12.2026 22:56" (the killed one) and the older
  "22:37". **Both load correctly** (user-confirmed).
- **Correction to an initial reading:**
  - The small diff is *not* a partial save. The game overwrote an existing slot with nearly
    identical content; an earlier new-slot save changed about 68 KB.
  - Diff size says nothing about whether a save is complete.
- **Follow-up session** (load only, normal exit): byte diff 0, including `0x210`. The close-time
  checksum write rewrote the same stale value.
- **Verdict:** [R]
  - For raw cards, data written by the game reached the OS before the kill and survived.
  - `fwrite` without `fflush` was enough at this timing, because each card access seeks, which
    pushes out the C runtime buffer [I: mechanism].
  - Only PCSX2's own checksum stays stale. Practical impact: a save-state load would see a CRC
    mismatch and auto-eject, which is harmless.

### T5c — `.bin` (no-ECC) card, kill 3.45 s after the OSD message

- **Before the kill:** after the BIOS format and a normal exit, `RgsSlot1.bin` (8,388,608 B) existed
  and **no `.binx`** was left: [R] normal close converts back and deletes the temp file
  (`MemoryCardFile.cpp:361-366`).
- **After the kill:**
  - `RgsSlot1.bin` was **unchanged**.
  - The orphan `RgsSlot1.binx` (8,650,752 B, raw with ECC) was **added** and contains the save.
  - The orphan was backed up to `sessions\20261205-215925\memcards-after-kill\`.
- **Next boot (game), unattended by any tool:**
  - The game reported **"Keine gespeicherten Syberia 2-Daten … Steckplatz 1"**.
  - After the normal exit, `RgsSlot1.binx` was **removed** and `RgsSlot1.bin` is byte-identical to
    its pre-kill state (SHA-256 equal; only the mtime changed).
  - [R] **PCSX2 overwrote the orphan from the stale original at the next open and then deleted it.
    The save is irrecoverably lost** without an external backup (`MemoryCardFile.cpp:298-301`,
    AP §7.2).
- **Recovery test:**
  - The backed-up `.binx` was copied unchanged as `RgsSlot1.ps2` into a fresh profile
    (`run-20261205-220116`).
  - The game **lists and loads the save** (user-confirmed).
  - [R] **An orphan `.binx`/`.mc2x` is a valid raw (ECC) PS2 card image.** Recovery needs no
    conversion code: offer it as a separate `.ps2` card, or convert it back to `.bin` on explicit
    user request.

### Design consequences (brief §7, plan §4.5)

1. **The crash-recovery feature is technically reliable and is confirmed.**
   - Detect `<card>.binx` / `<card>.mc2x` next to its original while no PCSX2 is running.
   - Snapshot it immediately as a separate recovery version.
   - Block launcher-mode starts until the user decides.
   - Never overwrite the original automatically.
2. **Passive mode must scan for orphans as soon as the last PCSX2 process disappears**, because the
   next PCSX2 start destroys them (T5c).
3. **Folder cards** have no comparable orphan: lost data is simply not on disk (T5a).
   Raw `.ps2` cards survive this kill timing (T5b).
4. **Exit code -1** (killed) or a missing normal shutdown in the log marks an unclean session.
   Mode A should then run the orphan scan *and* warn that the last seconds of saves may be missing.

## T6 — start-up failures in `-batch` mode

| Case | What happened | Exit code | Duration | Detectable via |
|---|---|---|---|---|
| T6a: boot file does not exist | Log: `ReportErrorAsync: Fehler beim Starten: Der angegebene Dateiname '…' existiert nicht.` The process exits on its own | **0** | 1.7 s | Log only |
| T6b-1: configured BIOS file missing, another BIOS in the folder | Log: `Configured BIOS '…' does not exist, trying to find an alternative.` → the **game boots normally** with another BIOS from the same folder (`LoadBIOS`, `pcsx2/ps2/BiosTools.cpp:317-331`) | 0 | normal | Log only |
| T6b-2: BIOS folder empty | Log: `Searching for a BIOS image in '…'` → `ReportErrorAsync: Fehler beim Starten: PCSX2 benötigt ein PlayStation 2 BIOS …`. The process exits on its own; no card files are created | **0** | 1.7 s | Log only |
| T6c: unknown CLI option | **Modal** dialog "Unknown parameter: '-rgsunknownoption'"; exits after OK | **1** | until the user clicks | Exit code |
| (T0 attempt 1) wrong or missing `SettingsVersion` | Modal "reset all settings?" dialog; "No" → exit | **1** | until the user clicks | Exit code |

**Verdict:** [R] AP §5.1 is corrected.
- VM start-up failures (missing ISO, missing BIOS) **do not hang** in `-batch` mode in 2.8.2. They
  exit within about 2 s **with exit code 0**. No dialog stays open, at least none that blocks the
  process.
- Only argument or settings rejection *before* the VM starts gives exit code 1, after a modal dialog.

**Design consequences for Mode A:**
- Never treat exit code 0 as "the game ran".
- Parse the private `-logfile` for `ReportErrorAsync`.
- Treat a session shorter than a few seconds without `McdSlot` lines as "did not start".
- Never sync or snapshot as if a session happened.

## T7 — per-launch slot override with `-gamecfg`

- **Result:** **not possible with PCSX2 2.8.2.** The binary shows the modal "Unknown parameter:
  '-gamecfg'" and exits with code 1. The user's base INI was untouched
  (`Slot1_Filename = RgsSlot1.ps2`).
- `pcsx2-qt -help` of 2.8.2 (captured to `C:\RGS-Test\pcsx2-2.8.2-help.txt`) lists every option of
  the source clone **except `-gamecfg`** (source: `pcsx2-qt/QtHost.cpp:2152, 2265`).
- **Verdict:** [R] AP §2.2/§5.1 "Option A (`-gamecfg`)" does not apply to 2.8.2. A launch-specific card
  redirect is only possible via a separate `-datapath` profile, which T0 confirmed works.
- **Design consequence:** RetroGameSync must detect the PCSX2 version and must not rely on `-gamecfg`
  unless the version supports it. v1 does not redirect cards at all; it syncs the user's cards
  in place at the session boundary (AP §6.4).

## T8 — transplant a folder-card save directory

- **Source:** `run-20261205-214154` card, directory `BESLES-52831syberia2` (last written 22:52).
- **Targets:** two fresh profiles with a folder card in slot 1. Each got a copy of the source
  `_pcsx2_superblock` (formatted) plus the save directory.

| Case | Contents | Result |
|---|---|---|
| T8a (`run-20261205-220932`) | Save directory **with** `_pcsx2_index` | The game lists and loads the save (user-confirmed). Manifest diff: no card changes |
| T8b (`run-20261205-220933`) | Save directory **without** `_pcsx2_index` | The game lists and loads the save (user-confirmed). No card changes; PCSX2 did not recreate the index (no write happened) |

**Verdict:** [R] per-save-directory transfer between folder cards works, with or without the index,
at least for Syberia II.

**Still [I]:**
- Without the index, file order and PS2 timestamps fall back to host metadata (AP §2.4). Syberia II
  showed no visible effect, but games that depend on file order could ("may not work for all games
  (ie. GTA)", `MemoryCardFolder.cpp:1731`).
- PS2 dates in the BIOS browser were not compared.
- **Design:** keep AP §6.3 and always sync `_pcsx2_index` as part of the unit. Transfers without it
  are a degraded fallback only.
- Copying a formatted `_pcsx2_superblock` from another card was accepted by PCSX2. This makes
  creating a destination card on another device simple.

## T12 — version match (source clone vs. binary)

- [R] **The source clone `../PCSX2` is newer than the tested binary 2.8.2.** Proof: `-gamecfg` exists in
  the clone but is rejected by 2.8.2 (T7).
- Every other behaviour tested so far matched the source analysis: settings version, BIOS fallback,
  memcard open/close/flush, filtering, `.bin` conversion, log lines.
- **Consequence:** AP line references describe the clone. Where behaviour matters, Phase 0 results
  are authoritative for 2.8.2.
- **Open:** the exact tag/commit of the clone (plan §5, item 4).

## Template (copy per test)

### Tn — <title>

- **Date / PCSX2 version / card type:**
- **Steps performed:**
- **Evidence:** session folder `C:\RGS-Test\run-…\sessions\…` (`session.json`, `diff.json`, log excerpt)
- **Observation:**
- **Verdict:** [R] confirmed / [R] refuted / inconclusive
- **Consequence for the design:**
- **Architecture-proposal sections to update:**
