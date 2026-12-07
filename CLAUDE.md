# CLAUDE.md

This file guides Claude Code when working in this repository.

## Project

**RetroGameSync** ("Your games. Your saves. Your cloud.", retrogamesync.org) is an independent,
cross-platform open-source solution for syncing, backing up and restoring emulator saves, and
later saves from native console clients.

- **License:** AGPL-3.0-or-later.
- **Hosting models:** local-only, self-hosted (Docker Compose), and an optional official cloud. The
  official cloud must never be required, and there must be no hidden connections to it.
- **First emulator:** PCSX2. It must not become a core dependency: everything emulator-specific
  lives behind an adapter.
- **PCSX2 itself is never modified.**

**Top rule:** never compromise the integrity of a user's game save for the sake of sync convenience.

### Key documents

- `docs/architecture-proposal.md` — PCSX2 analysis and target architecture ("AP").
- `docs/plan-phase0-phase1.md` — current implementation and test plan.
- `docs/phase0/results.md` — runtime validation results (to be created).

### Current phase: Phase 1 done; Phase 2 started (optional self-hosted server sync, ADR-0006)

- **Not in scope now:** production cloud, payment system.
- **Server sync:** the server lives in `RetroGameSync/RetroGameSync-Server` (`rgs-protocol` is
  pinned to a commit of it). Sync stays optional; nothing is sent before the user pairs. Uploads
  only so far; downloads must go through the existing restore engine (ADR-0006 "Later steps").
- **Runtime tests:**
  - only with an isolated `-datapath` test profile and test cards,
  - never the user's real PCSX2 data root (`%USERPROFILE%\OneDrive\Dokumente\PCSX2`),
  - never commit BIOS or game images.
- **Labels:** keep [V] (verified in source), [I] (inferred, unconfirmed) and [R] (confirmed at
  runtime).
- **Citations:** every technical conclusion about PCSX2 cites file + function/line.
- **Upstream reports:** report possible PCSX2 bugs only after a reproducible confirmation.
- **Third-party code:** no copying without a license review. Record every dependency and its license
  in `docs/dependencies.md`.
- **Decisions:** record architecture decisions as ADRs in `docs/adr/`. Make no irreversible decisions
  about third-party saves, licensing or external infrastructure without asking the user.

### Binding save-safety rules (from the project brief)

- Never overwrite a save without a restorable backup.
- Never auto-delete the only version of a save.
- Never touch memory cards that are in use (no PCSX2 process running).
- Use cryptographic content hashes, not mtimes, for change detection and integrity.
- Use atomic file operations where possible, and verify downloaded or staged data before activating it.
- On conflict, keep both versions. Never merge binary data.
- Account for crashes, power loss, network interruptions and partial transfers.
- Write automated tests for every safety-critical function.

## Repository layout

```
Dokumente/
├── GitHub/
│   └── RetroGameSave-PCSX2/    # This project (working directory, GitHub repository)
│       └── CLAUDE.md
└── RetroGameSave/
    └── PCSX2/                  # Local PCSX2 clone — READ ONLY reference, never modify
```

- The PCSX2 clone lives at `../../RetroGameSave/PCSX2` (added to the session as an extra working directory;
  start Claude Code with `--add-dir ../../RetroGameSave/PCSX2` if it is missing). It is **not** a git
  checkout, so there is no commit hash; if a version is needed, derive it from the sources
  or ask the user.
- Never edit, build, or generate files inside `../../RetroGameSave/PCSX2`. Read and search only.
- `../../RetroGameSave/PCSX2/AGENTS.md` contains PCSX2's own contributor rules for AI agents; they apply to
  contributions to PCSX2, not to this project, but are useful background.

## Analysis scope

1. Memory card architecture and file formats (raw `.ps2` images vs. folder cards).
2. Folder Memory Card implementation.
3. Game identification and metadata (serial, CRC, title, disc version).
4. Game startup and shutdown lifecycle.
5. Memory card write operations, flush timing, and data consistency.
6. Command-line interfaces and external integration possibilities.
7. Licensing requirements for reusing existing code.

Also identify race conditions, data-corruption risks, compatibility issues, and
synchronization conflicts, and determine how a companion app can sync saves reliably.

## Key PCSX2 entry points (starting points, verify before citing)

Paths are relative to `../../RetroGameSave/PCSX2`.

| Topic | Location |
|---|---|
| Memory card plumbing, open/close, auto-eject, card listing/creation | `pcsx2/SIO/Memcard/MemoryCardFile.cpp` (`FileMcd_EmuOpen`, `FileMcd_EmuClose`, `FileMcd_Reopen`, `AutoEject::*`) |
| Folder memory cards | `pcsx2/SIO/Memcard/MemoryCardFolder.{h,cpp}` (`FolderMemoryCard`, `NextFrame`, `Flush`, `FlushSuperBlock`, `FlushFileEntries`; on-disk files `_pcsx2_superblock`, `_pcsx2_meta`, `_pcsx2_meta_directory`, `_pcsx2_index`) |
| SIO memory card protocol | `pcsx2/SIO/Memcard/MemoryCardProtocol.{h,cpp}` |
| Memory card path config | `pcsx2/Pcsx2Config.cpp` (`EmuFolders::MemoryCards`, `Mcd[slot].Filename`) |
| VM lifecycle | `pcsx2/VMManager.cpp` (`VMManager::Initialize`, `Shutdown`, `Reset`, `UpdateDiscDetails`; host callbacks `Host::OnVMStarted`, `Host::OnVMDestroyed`, `Host::OnGameChanged`) |
| Game identification | `pcsx2/GameDatabase.{h,cpp}`, `pcsx2/GameList.{h,cpp}`, `pcsx2/CDVD/` |
| Command line | `pcsx2-qt/QtHost.cpp` (`QtHost::ParseCommandLineOptions`: `-batch`, `-nogui`, `-elf`, `-state`, `-statefile`, `-fullscreen`, `-bigpicture`, …) |
| External IPC | `pcsx2/PINE.{h,cpp}` (PINE protocol: `MsgVersion`, `MsgTitle`, `MsgID`, `MsgUUID`, `MsgGameVersion`, `MsgStatus`, save/load state) |
| License | `COPYING.GPLv3`; source files carry `SPDX-License-Identifier: GPL-3.0+` |

## Working conventions

- Prefer Grep/Glob/Read over shell commands for exploring `../../RetroGameSave/PCSX2`.
- Distinguish clearly between facts verified in the source and assumptions or inferences.
- Licensing: PCSX2 code is GPL-3.0-or-later. It can legally be combined with AGPL-3.0 code
  (§13 of both licenses), but project policy is to reimplement formats rather than copy code.
  Flag any proposal that would copy code.
- Do not commit or distribute BIOS files, game images, or other proprietary console data.
- The user communicates in German; documents may be written in English unless asked otherwise.
