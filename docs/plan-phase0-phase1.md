# RetroGameSync — Implementation and Test Plan (Phase 0 and Phase 1)

Status: Draft 1 · 2026-12-05
Basis: [`architecture-proposal.md`](architecture-proposal.md) (cited as "AP §n"), project brief of 2026-12-05.

Guiding principle: **Never compromise the integrity of a user's game save for the sake of
synchronization convenience.**

Labels used throughout:
- **[V]** verified in PCSX2 source
- **[I]** inferred, needs confirmation
- **[R]** confirmed by a runtime test in Phase 0. This label is introduced by this plan.

---

## 1. Scope

| In scope now | Explicitly out of scope now |
|---|---|
| Phase 0: runtime validation of AP §11 | Production cloud service |
| Phase 1: local proof of concept (no network) | Payment system |
| Test harness, fixtures, automated tests | Full desktop or web UIs |
| Architecture decision records (ADRs) | Server/API implementation (Phase 2) |

---

## 2. Environment findings (2026-12-05)

| Item | Finding | Consequence |
|---|---|---|
| PCSX2 binary | Installed: `C:\Program Files\PCSX2\pcsx2-qt.exe`, version **2.8.2.0** (file version info, `emulog.txt` header "PCSX2 v2.8.2") | Phase 0 can run against 2.8.2 |
| PCSX2 source clone `../PCSX2` | Not a git checkout. Version unknown. `svnrev.h` is generated at build time | **Open:** is the clone the v2.8.2 source? Otherwise line references may not match the binary under test |
| User data root | `%USERPROFILE%\OneDrive\Dokumente\PCSX2` (Documents folder redirected; OneDrive itself disabled per user). Contains `inis`, `logs`, empty `bios`, empty `memcards` | Phase 0 **never** uses this root. All tests use an isolated `-datapath` profile (§3.1) |
| PS2 BIOS | **None present** | **Blocker:** PCSX2 cannot boot anything without a BIOS (`LoadBIOS`, `pcsx2/VMManager.cpp:1461`) [V] |
| Test software | None | **Blocker:** a homebrew or legally owned title that writes to the memory card is needed |
| Toolchains | `git` present; Python missing (only the Store stub); Rust, Go, Node, .NET, Docker, CMake missing | Phase 0 harness is written in **PowerShell 5.1** (no installs needed). Phase 1 needs a toolchain (ADR-0002) |

---

## 3. Phase 0 — Technical validation

### 3.1 Test isolation rules (binding)

1. **Test profile only.** All runs use `pcsx2-qt.exe -datapath <TESTROOT>`, which gives
   `<TESTROOT>\PCSX2` as the data root (AP §2.2).
   - `<TESTROOT>` = `C:\RGS-Test\run-<timestamp>\`, outside any user data folder.
2. **Hard abort** if the harness resolves any path inside the user's real data root.
3. **Pre-seeded `inis\PCSX2.ini`** in the test profile:
   - `[UI] SetupWizardIncomplete=false`, so the first-run wizard does not block `-batch`.
     The key is set when no INI exists (`pcsx2-qt/QtHost.cpp:1388, 1432`) [V].
   - `[Folders] Bios=` pointing at the test BIOS folder (`pcsx2/Pcsx2Config.cpp:2305, 2331`) [V].
   - `[Filenames] BIOS=` set to the BIOS file name (`Pcsx2Config.cpp:1724`) [V].
   - That the wizard is fully suppressed this way is [I] and is checked in T0.
4. **Test data only:**
   - test memory cards created fresh per run,
   - never the user's real saves,
   - BIOS and game images are provided by the user and are **never** copied into the repo,
     uploaded, or logged with their contents.
5. Every run snapshots before and after: SHA-256 of every file plus size and mtime, as a JSON
   manifest. Test artefacts stay in `<TESTROOT>`.
6. **No forced kills except in T5.** If a modal dialog blocks, the harness reports and waits;
   the user decides.

### 3.2 Harness (to be written now, no extra installs)

`tools/phase0/` (PowerShell 5.1):

| Script | Purpose |
|---|---|
| `New-TestProfile.ps1` | Creates `<TESTROOT>`, the pre-seeded INI and the memcard layout (raw `.ps2`, folder card, `.bin`) |
| `Get-TreeManifest.ps1` | Recursive SHA-256 + size + mtime → JSON; also hashes raw images excluding bytes `0x210–0x217` |
| `Compare-Manifest.ps1` | Diff of two manifests (added/removed/changed, mtime-only changes) |
| `Invoke-Pcsx2Session.ps1` | Starts `pcsx2-qt -batch -datapath … -logfile … -- <target>`; records start/exit time, exit code and PID; waits for exit; collects the log |
| `Watch-Tree.ps1` | `FileSystemWatcher` event log with timestamps, for flush-latency tests |
| `Test-FileShare.ps1` | Tries read, write, rename and delete on a path; records the Win32 error |

Results go to `docs/phase0/results.md`, using the template in §3.4.

**Status 2026-12-05:** all scripts are written; there is also a shared module, `Rgs.Phase0.psm1`.

**Smoke-tested without PCSX2** in a scratch folder:
- profile creation and INI content,
- manifest and diff, including correct classification of `ChecksumOnly` (raw-card checksum region
  only), `MtimeOnly` and orphan `*.binx` files,
- the sharing probe against a file held with DenyWrite: read allowed, write and rename denied with
  `0x80070020`,
- the safety guard: it rejects the real data root and paths outside the test base.

Not yet run against PCSX2, because the BIOS and test software are missing.

### 3.3 Test cases

Each test names the AP claim it resolves. "Manual" steps are done by the user inside the emulator,
because in-game save actions cannot be automated without PINE memory writes.

| ID | Claim (AP) | Procedure | Pass criterion / what we record |
|---|---|---|---|
| **T0** | Isolation works | Create the profile. Run `-batch` with the BIOS only (`-bios`), then quit via the menu | No wizard appears; only `<TESTROOT>` changes; the user root is unchanged (manifest diff) |
| **T1** | Mode A end-to-end (§11.1, §4.2) | For each card type (raw `.ps2`, folder, `.bin`): boot the test title → save in game → quit PCSX2 normally | Process exits on its own after VM stop; the post-exit manifest contains the save; no `*.binx`; log contains `FolderMcd: Done!` (folder) |
| **T2** | Raw checksum `0x210` (§11.2, AP §2.3) | Raw card: boot → no save → quit. Repeat with one save | Bytes `0x210–0x217` changed or not; mtime changed or not; any other byte changed or not. Decides the comparison-hash design |
| **T3** | Folder flush latency, no flush while paused (§11.3, AP §2.4/§2.5) | Folder card + `Watch-Tree`: save → pause immediately → wait 60 s → unpause → wait → quit | Timestamps of the first host write relative to save, pause and unpause |
| **T4** | Windows sharing (§11.4) | During a session: `Test-FileShare` on the raw card, the loaded folder-card save file, `_pcsx2_index`, and an *unloaded* save directory (filtered out) | Matrix of allowed/denied operations with Win32 error codes |
| **T5** | Crash/kill (§11.5, AP §4.3) | Raw, folder and `.bin`: save → kill the process with `Stop-Process -Force` within ~1 s → manifest → **back up the whole profile** → start PCSX2 again → quit → manifest | What was lost; whether `<name>x` exists after the kill and whether it is overwritten on the next start (AP §7.2). **This defines the crash-recovery feature (brief §7)** |
| **T6** | Startup failure in batch (§11.6, AP §5.1) | (a) missing BIOS, (b) non-existent ISO, (c) unknown CLI option | Does the process stay alive with a dialog? Exit code? Log lines? |
| **T7** | `-gamecfg` slot override (§11.7) | Launch-specific INI with `[MemoryCards] Slot1_Filename=staging\test.ps2` | Does the log show `McdSlot 0 [File]: …staging\test.ps2`? Is the user INI untouched? |
| **T8** | Per-directory transplant (§11.8, AP §6.3) | Copy a save directory plus its `_pcsx2_*` files from folder card A to folder card B (PCSX2 not running) → boot → the game sees the save; PS2 dates in the BIOS browser | Save loads, order and dates preserved. Repeat without `_pcsx2_index` to confirm the documented degradation |
| **T9** | Case collisions (§11.9) | Windows only now: create folder-card dirs differing only by case → observe behaviour. Linux run deferred | Record behaviour; Linux part listed as open |
| **T10** | PINE status timing (AP §5.3), optional | Enable PINE in the test INI; poll `MsgStatus` at 10 ms during quit; correlate with `FolderMcd: Done!` | Confirms that `Shutdown` is reported before cards close (R6). Decides whether PINE has any value |
| **T11** | Upstream observation §8.1 (auto-eject on reopen) | Folder card in slot 1 and 2 → disc swap in session | OSD/log "ejecting" per slot. **Not reported upstream until reproducible** (brief §14) |
| **T12** | Version match | Compare the log header (`PCSX2 v…`) and behaviour against source references | Note any line-ref drift |

**Coverage limits that remain after Phase 0:**
- Linux and macOS runs (AP R1–R3 on POSIX).
- Power-loss behaviour: it can only be approximated by kill tests.
- Behaviour across PCSX2 versions other than 2.8.2.

### 3.4 Result template (`docs/phase0/results.md`)

Per test:
- ID, date, PCSX2 version, card type
- Steps actually performed
- Observations, with log excerpts and manifest diffs attached
- Verdict: **[R] confirmed / [R] refuted / inconclusive**
- Consequence for the design
- AP sections to update

After Phase 0, the AP is updated so that every [I] it relies on becomes [R], or stays [I] with a
stated reason.

### 3.5 Phase 0 exit criteria

- T0–T8 executed on Windows with PCSX2 2.8.2.
- T2, T3 and T5 are conclusive, because they decide the hashing, quiescence and crash-recovery design.
- Open items documented.
- The user approves starting Phase 1.

---

## 4. Phase 1 — Local proof of concept

### 4.1 Decisions needed before coding (ADRs)

| ADR | Topic | Status |
|---|---|---|
| ADR-0001 | License AGPL-3.0-or-later | **Accepted** (project brief) |
| ADR-0002 | Implementation language/toolchain | **Proposed** — needs approval |
| ADR-0003 | Local snapshot store format | Proposed with Phase 1 |
| ADR-0004 | Hash algorithm | Proposed: SHA-256 (ubiquitous, available in every stack and in PowerShell for cross-checks) |

**ADR-0002 proposal: Rust for the core, adapters and CLI.**
- **Pros:**
  - single static binaries for Windows, Linux and macOS,
  - no runtime to install for end users,
  - strong typing for the safety-critical file logic,
  - good crates for SQLite, hashing and filesystem watching,
  - the same language can later serve the Phase 2 server (`axum`), so API types are shared.
- **Alternative: Go.** Simpler toolchain and equally good static binaries, but a weaker type system
  for the invariants.
- **Alternative: C#/.NET.** Good desktop UI story, but a heavier runtime.
- **Native console clients** (3DS, Vita) will be C homebrew in any case. They talk only to the
  documented API, not to the core library.
- **Requires installing** `rustup` (Rust toolchain, MIT/Apache-2.0) on this machine. **Needs user
  approval.**

### 4.2 Repository layout (Phase 1)

```
RetroGameSave Connector/        (repo root; suggested repo name: retrogamesync)
├── crates/
│   ├── rgs-core/        # emulator-independent: units, hashing, snapshot store, state DB,
│   │                    # change detection, conflict detection, restore, safety invariants
│   ├── rgs-adapter-api/ # EmulatorAdapter trait + shared types
│   ├── rgs-pcsx2/       # PCSX2 adapter: data-root/INI resolver, card discovery, unit
│   │                    # extraction, validators, process detection, crash-artefact scan
│   └── rgs-cli/         # `rgs` command line (scan, status, snapshot, restore, launch, watch)
├── tests/fixtures/      # synthetic, generated test cards (no copyrighted content)
├── tools/phase0/        # PowerShell harness
├── docs/ (architecture, ADRs, phase0 results, dependencies.md)
└── README.md, LICENSE, CONTRIBUTING.md, SECURITY.md, CODE_OF_CONDUCT.md, CHANGELOG.md,
    CLAUDE.md, AGENTS.md
```

### 4.3 Core concepts

- **SaveUnit:**
  - `{adapter, card_id, unit_key, kind}`.
  - Kind is `FolderSaveDir`, `FolderSuperblock`, `RawImage` or `NoEccImage`.
  - `unit_key` is the save directory name or the card file name (AP §6.3).
- **Snapshot:**
  - An immutable, content-addressed copy of one unit: a manifest of files with SHA-256 and size.
  - Blobs are stored by hash under `<rgs-data>/store/sha256/ab/cd…`.
  - Written as temp file → fsync → rename → fsync of the directory.
- **State DB (SQLite, WAL):**
  - per unit: `base_snapshot`, `last_seen_hash`, `status`
  - plus `events` (audit log), `devices` and `conflicts`.
- **Quiescence gate:**
  - `is_safe_to_touch(card)`, where "safe" means no PCSX2 process is running (by name/path) and the
    RetroGameSync session lock is held.
  - The gate is checked again right before each rename.

### 4.4 Safety invariants → implementation → test

| Brief §6/§7 rule | Mechanism | Automated test |
|---|---|---|
| Never overwrite without a restorable backup | `apply()` first snapshots the current local unit; it refuses if the snapshot fails | Fault injection: make the store read-only → apply must fail with local data unchanged |
| Never auto-delete the only version | Store GC never deletes a unit's latest snapshot or any snapshot referenced as base/head | Property test over random GC sequences |
| Never modify cards in use | Quiescence gate before *and* right before the final rename; abort if PCSX2 appears | Fake process provider simulating PCSX2 starting mid-apply |
| Cryptographic hashes | SHA-256 per file plus a unit manifest hash; verified on read | Corrupt a blob byte → restore refuses |
| Atomic file operations | Staging dir on the same volume → rename per file. For multi-file folder units: journal + rename of the whole save directory (`dir.rgs-new` → swap) | Crash simulation: kill between steps (test-only hook) → recovery resumes or rolls back; never a mixed state |
| Verify before activation | Validators (AP §6.6) run on staged data | Invalid superblock, broken YAML, wrong size → rejected |
| Keep both on conflict | Conflict creates a separate snapshot and exports it as a conflict card or file (AP §6.5) | 3-way cases: local-only / remote-only / both / delete-vs-modify |
| No binary merge | No code path merges bytes | Review rule + test that conflicts never produce a mixed blob |
| Crash/power loss | Write-ahead journal in the state DB; startup recovery | Kill-at-every-step test matrix |
| Network loss | Not applicable in Phase 1 (local only). The interface is already designed so transfers are staged | — |
| Offline usable | Phase 1 is entirely local | — |

### 4.5 Crash recovery (brief §7) — design depends on T5

Candidate behaviour, to be finalised after T5:
- On every scan, and **before** any launch, look for:
  - `<card>.binx` / `<card>.mc2x` next to the original,
  - `_pcsx2_index.invalid.bak`.
- If found:
  1. Snapshot the orphan as a separate **recovery version**.
  2. Mark the card "needs attention".
  3. In launcher mode, **refuse to start PCSX2** until the user decides. PCSX2 would otherwise
     overwrite the orphan (`MemoryCardFile.cpp:298-301`) [V].
- Never automatically replace the original.
- Convert `.binx` back to `.bin` only on explicit user request. The ECC-strip conversion is a
  reimplementation, not copied code.
- **Limitation:** in passive mode the user may start PCSX2 before RetroGameSync notices.
  - Mitigation: the watcher snapshots any `*x` orphan as soon as it is seen while no PCSX2 is
    running, i.e. right after a crash.
  - [I] It cannot prevent the overwrite if PCSX2 is restarted immediately.

### 4.6 Milestones

| M | Deliverable | Acceptance |
|---|---|---|
| M0 | Toolchain, repo skeleton, CI (local `cargo test`), lint, open-source files | `cargo test` green; license headers present |
| M1 | PCSX2 resolver: data root (portable / `-datapath` / OS default), `PCSX2.ini` + `gamesettings` overlay, slot → card path, card type detection | Unit tests on fixture INIs; on this machine it resolves the real root **read-only** |
| M2 | Unit extraction and validators: folder save dirs with sidecars, raw images (magic, size), `.bin`, orphan detection | Synthetic fixtures; malformed fixtures rejected |
| M3 | Snapshot store + state DB + change detection (content hash; raw `0x210` rule per T2) | Change and no-change cases; mtime-only change gives "unchanged" |
| M4 | Restore (to the original location with a pre-backup, or export as a separate card) + conflict detection (local multi-"device" simulation with two state DBs) | Invariant tests §4.4 |
| M5 | Process detection + quiescence gate + `rgs launch` (Mode A, local only) + `rgs watch` (Mode B skeleton) | Fake-process tests; one manual end-to-end run with the test profile |
| M6 | Crash-recovery scan (§4.5) | Fixture with orphan `.binx` → recovery version created, launch blocked |

**Fixtures:**
- All memory card test images are **generated synthetically** by our own test code, as formatted
  PS2 card structures with dummy save directories.
- Plus artefacts captured in Phase 0 from the test profile.
- Captured artefacts are included only if they contain no copyrighted game data, i.e. homebrew
  saves only.

---

## 5. Resources needed from the user (blockers)

| # | Resource | Why | Notes |
|---|---|---|---|
| 1 | **PS2 BIOS** dumped from your own console | PCSX2 cannot boot without one | Placed by you into a test-only folder (path to be agreed). Never committed or uploaded |
| 2 | **Test software that saves to the memory card** | T1–T5, T8 | Option A: a legally owned game image (yours). Option B: PS2 homebrew such as a file manager that can create files on `mc0:`. License to be checked before use |
| 3 | **Approval for ADR-0002** (Rust) and for installing `rustup` | Phase 1 | Download from rust-lang.org; or name a different stack |
| 4 | **Source of the `../PCSX2` clone** (tag/commit) | Line references vs. binary 2.8.2 | If unknown, a v2.8.2 checkout would be ideal |
| 5 | Time for the manual in-game steps of T1–T5, T8, T11 | In-game saving cannot be automated without PINE writes | About 1–2 hours in total |
| 6 | Later: a Linux machine/VM | POSIX locking/race tests | Not blocking Phase 0 on Windows |

---

## 6. Open questions and risks

| ID | Question / risk | Owner |
|---|---|---|
| Q1 | Does `-batch` with a pre-seeded INI fully suppress the first-run wizard? (T0) | Phase 0 |
| Q2 | Exact Phase 1 behaviour if the user runs PCSX2 from several data roots (portable + installed) | Phase 1 design |
| Q3 | Folder-unit atomic swap on Windows: a directory rename fails if any handle is open (antivirus, Explorer) → retry/backoff policy | Phase 1 |
| Q4 | Raw-card comparison hash: exclude `0x210–0x217`? Depends on T2 | Phase 0 |
| Q5 | Do unloaded (filtered-out) folder save directories stay untouched during a session? (T4) — needed for future Mode C | Phase 0 |
| R-A | PCSX2 behaviour changes between versions → compatibility matrix per release | Ongoing |
| R-B | Users may store memcards in a cloud-synced folder → doctor check warns | Phase 1 (`rgs doctor`) |
| R-C | Repository location: the project currently lives below a folder named `OneDrive`; no sync client is active (user confirmed), so no action needed | — |
