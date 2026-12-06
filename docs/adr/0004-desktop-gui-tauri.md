# ADR-0004: First desktop GUI with Tauri 2

- **Status:** Accepted (decided with the project owner, 2026-12-05)
- **Date:** 2026-12-05

## Context

The project brief excluded "complete user interfaces" for now. After Phase 1 the project owner
asked for a first GUI that shows the user's PS2 saves **without game images** and can back up and
restore them. This is a deliberate, limited extension of the brief, not the full desktop client.

## Decision

1. **Technology:** Tauri 2 (Rust backend, HTML/CSS/JS frontend in the system WebView; WebView2 on
   Windows). Plain HTML/CSS/JS without Node/npm or a bundler. The frontend can later be reused for
   the Phase 2 web UI.
2. **Scope of the first version:** view cards, saves, status and stored versions; back up now;
   restore a stored version after an explicit confirmation dialog.
3. **No images:** no covers, screenshots or 3D save icons. Only text: the serial from the save
   directory name and the title the game wrote into the save's `icon.sys`.
4. **One write path:** the GUI calls the same service functions as the CLI (session lock,
   PCSX2 quiescence gate, pre-backup, staged and journaled restore, verification). The GUI has no
   file-writing code of its own.
5. **Raw cards:** the saves inside raw images are listed by a read-only reimplementation of the
   PS2 memory card file system. Sync and restore still treat a raw card as one unit (ADR-0003);
   the GUI says so.

## Consequences

- Many new (build-time) dependencies through Tauri; all must be registered in
  `docs/dependencies.md`.
- Windows needs the WebView2 runtime (part of Windows 11).
- Per-save restore for raw cards needs writing the PS2 card file system and is out of scope.
