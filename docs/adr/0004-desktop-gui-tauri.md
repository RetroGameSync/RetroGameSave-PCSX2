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

## Amendment 1 (2026-12-06): German UI and launcher

- The app UI is German (the owner's language); the CLI and documentation stay English. Stable
  codes (e.g. restore blockers) let the UI translate engine messages.
- **Launcher:** a save's serial is mapped to a disc image through PCSX2's own game list cache
  (`<cache>/gamelist.cache`, read-only reimplementation of the format, `GameList.cpp`
  `LoadEntriesFromCache`; unknown cache versions are refused, not guessed). If PCSX2 has no entry,
  the user picks the file once; only the path is stored (state DB schema v3, `game_files`). The
  PCSX2 program can be picked the same way (`settings`).
- "Spielen" runs the existing guarded session (backup → PCSX2 `-batch` → wait → backup) in a
  background thread; the session holds the lock, so backup/restore cannot run meanwhile.
- A save cannot be loaded into a game from outside: PS2 games read saves through their own menus.
  The app starts the game; the user loads the save in the game.
- New dependency `tauri-plugin-dialog` (native file dialog); it raises the app's minimum Rust to
  1.92 through `rfd`. The CLI and core crates keep 1.89.

## Amendment 2 (2026-12-06): games page

A "Spiele" page lists every PS2 game from PCSX2's game list (one image per serial, existing files
only) plus games the user chose, with the saves found for each serial on all cards. Games can be
started without a save. The backend only starts games it resolves itself from a serial; the UI
never passes a file path to start.
