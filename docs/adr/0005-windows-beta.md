# ADR-0005: Windows beta for non-technical testers

- **Status:** Accepted (decided with the project owner, 2026-12-06: "Ja, Stufe 1")
- **Date:** 2026-12-06

## Context

The desktop app (ADR-0004) works, but only for its developer: it is started from a build folder
with command-line options, has no installer, no settings screen and no help. The project owner
wants a version that friends can install and use without technical knowledge. This extends the
current phase (Phase 1 excluded full user interfaces) on purpose, like ADR-0004 did.

## Decision

Stage 1 is a **Windows beta for a small circle of known testers**:

1. **Installer:** the Tauri bundler builds a per-user NSIS installer (`*-setup.exe`, German,
   Start-menu entry, uninstaller, no administrator rights). The WebView2 runtime is part of
   Windows 11; on Windows 10 the installer downloads Microsoft's bootstrapper if needed.
2. **First-run setup instead of command-line options:** without options the app asks once which
   PCSX2 data folder to use. It offers what it finds (the standard folder in *Documents*, a portable
   PCSX2 installation) and "choose another folder". Nothing is backed up or changed before the user
   confirms. The choice is stored in the state database (`settings`), not in PCSX2's files.
   Command-line options still override the stored choice (developer and test use).
3. **Settings and About pages:** PCSX2 data folder, PCSX2 program, where backups are stored and
   how much space they use, the log file; version, license (AGPL-3.0-or-later), source code,
   third-party licenses.
4. **Log file:** `<state>/logs/retrogamesync.log`, plain text, rotated at 1 MiB (one old file kept).
   It records actions and errors with paths, never save contents. Testers can send it on problems.
5. **User guide:** a short German guide (`docs/user-guide-de.md`).
6. **Still excluded:** code signing, automatic updates, macOS/Linux packages. Each needs a
   decision by the project owner (cost, keys, infrastructure) and belongs to stage 2.

Safety rules stay unchanged. In particular the app never touches a PCSX2 folder the user has not
confirmed, and every write still goes through `rgs-app` (lock, PCSX2 gate, pre-backup, journal).

7. **PCSX2 start options** (added 2026-12-06 on the owner's request): switches for `-fullscreen`,
   `-fastboot` and `-bigpicture`, plus free-form extra options. They are passed on every
   "Spielen" and stored in the state database. Options that would change the data folder, the
   game or a state outside the guarded session are refused (`--`, `-batch`, `-portable`,
   `-datapath`, `-elf`, `-disc`, `-state`, `-statefile`, `-gameargs`, and the setup/update/help
   options). Resolution and upscaling have no command-line option in PCSX2
   (`pcsx2-qt/QtHost.cpp` `QtHost::ParseCommandLineOptions`, lines 2203–2344) [V]; they stay
   PCSX2 settings, which RetroGameSync does not edit.
8. **Publishing** (added 2026-12-06 on the owner's request): the source code is public at
   <https://github.com/RetroGameSync/RetroGameSave-PCSX2>, and the About page links there. A
   version tag (`v*`) builds the installer and creates a GitHub release as a **draft** with the
   installer and `SHA256SUMS.txt`; a tag with a suffix (`v0.1.0-beta.1`) is marked as a
   pre-release, and the tag must match the workspace version. The owner reviews and publishes the
   draft by hand; the workflow never publishes.

## Consequences

- Testers see a Windows SmartScreen warning ("unknown publisher") until the installer is signed.
- The beta works on the testers' real PCSX2 data. Before handing it out, the owner should run it on
  their own real data root for a while (only with their explicit consent, per CLAUDE.md).
- Building the installer needs the Tauri CLI (`cargo-tauri`), which downloads NSIS during the
  build; both are build tools and are registered in `docs/dependencies.md`.
- AGPL/GPL: a binary handed to others must come with the source or an offer to provide it, and
  with the third-party license notices. The source is published in the public GitHub repository,
  and the About page links to it (item 8).
