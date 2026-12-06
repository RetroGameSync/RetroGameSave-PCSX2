# Phase 1 — runtime checks

Manual end-to-end checks of the `rgs` CLI against PCSX2 2.8.2 on Windows 11, using a copy of an
isolated Phase 0 test profile (`C:\RGS-Test\…`, never the real PCSX2 data root). Test title:
Syberia II (SLES-52831), slot 1 = folder card, slot 2 = raw card (unformatted).

## M5-E2E-1 — launcher mode session (2026-12-05)

`rgs launch --data-root C:\RGS-Test\m5-e2e\PCSX2 --state C:\RGS-Test\m5-state --game "…\Syberia II.chd"`

| Step | Result |
|---|---|
| Pre-launch backup | 3 units stored (#1 card meta, #2 save dir, #3 raw card) |
| Command line | `pcsx2-qt.exe -datapath C:\RGS-Test\m5-e2e -batch -- <image>` |
| `rgs restore … --yes` and `rgs snapshot` while the session ran | Both refused: session lock held |
| User loaded the save, saved again, closed PCSX2 | PCSX2 exited with code 0 after ~2.5 min |
| Post-session backup | Exactly 1 unit changed (save dir → #4); card meta and raw card unchanged (content hash, despite PCSX2 closing both) |

[R] Session-boundary backup in Mode A works; process exit is a sufficient "cards are on disk"
signal for folder cards (consistent with Phase 0 T1b/T3).

## M5-E2E-2 — restored save loads in PCSX2 (2026-12-05)

1. `rgs restore --snapshot 2 --yes` replaced the save directory with the pre-session version;
   the session's save was kept as version #4. `rgs verify`: all OK.
2. Second `rgs launch` session: the user confirmed **the restored save appears in the game's load
   screen and loads**. Closed without saving; post-session backup reported 0 changed units.

[R] A save directory restored by `rgs` (staged, verified, swapped as a whole) is accepted by
PCSX2 and the game. Complements Phase 0 T8 (manual transplant).

## Also exercised

- `rgs watch --iterations 2 --settle 1`: immediate backup while PCSX2 is not running, 0 changes.
- Synthetic `.binx` orphan (`C:\RGS-Test\scan-orphan`): `rgs scan` reports
  `pcsx2.orphan_temp_card` and exits with 2. `rgs launch` refuses to start PCSX2 on any blocking
  finding; exercised in M6-FX-1 below.

## M6-FX-1 — crash leftover secured, launch blocked, converted (2026-12-05)

Fixture built from real Phase 0 artefacts: the stale `RgsSlot1.bin` from T5c (without the save) plus
the backed-up T5c leftover (with the save) placed as `RgsSlot1.binx`.

| Step | Result |
|---|---|
| `rgs scan` | `pcsx2.orphan_temp_card` (Error); leftover listed as unit `RgsSlot1.bin :: RgsSlot1.binx` (`crash_leftover`); exit 2 |
| `rgs launch --game …` | Backed up both units first (leftover → #1), then **refused to start PCSX2**; no PCSX2 process started |
| `rgs orphan --card RgsSlot1.bin --convert` | Shows the plan only |
| … `--yes` | Converted from the verified stored copy (#1 → #3), replaced `RgsSlot1.bin` via the restore engine (old content kept as #4), removed the leftover only after re-hashing it against #1 |
| Independent check | SHA-256 of the new `RgsSlot1.bin` equals a PowerShell reimplementation of the ECC strip (512 of every 528 bytes) of the leftover |
| `rgs verify` | All OK |

[V] The conversion matches PCSX2's own close-time conversion (`ConvertRAWtoNoECC`,
`MemoryCardFile.cpp:124-152`). Whether PCSX2 loads the converted card: see M6-E2E-1.

Known cosmetic issue: the pre-restore backup during `--convert` records a second version with the
same content as the pre-launch one (#2 and #4 are identical; blobs are deduplicated), because the
head had already moved to the converted version.

## M6-E2E-1 — recovered card loads in PCSX2 (2026-12-05)

`rgs launch` on the fixture after `rgs orphan --convert`. The user confirmed: **the Syberia II save
that PCSX2 had lost in Phase 0 T5c appears in the load screen and loads.** Closed without saving;
PCSX2 exited with code 0 and the post-session backup found 0 changed units, i.e. PCSX2's own
`.bin → .binx → .bin` round trip reproduced our converted image byte for byte.

[R] Crash recovery for no-ECC cards works end to end: leftover secured → launch blocked →
converted → PCSX2 accepts the card and the save.

## GUI-1 — save list read from real PCSX2 cards (2026-12-06)

`rgs saves` (same overview the desktop app shows) on Phase 0 profiles written by PCSX2 2.8.2,
read-only, state in a scratch folder:

| Card | Result |
|---|---|
| `run-20261205-213328/…/RgsSlot1.ps2` (raw, 8 MB with ECC) | 1 save: `BESLES-52831syberia2`, title "Syberia2" from `icon.sys`, serial SLES-52831, 188 KiB |
| `run-20261205-214154/…/RgsSlot1-Folder.ps2` (folder card) | Same save, title from the save folder's `icon.sys` |
| `run-20261205-214154/…/RgsSlot2.ps2` | Reported as unformatted; no listing attempted |
| `run-20261205-215819/…/RgsSlot1.bin` (no-ECC) | Formatted, no saves (matches Phase 0) |

[R] The read-only reimplementation of the PS2 card file system (`rgs-pcsx2/src/mcfs.rs`) parses
PCSX2-written raw cards. [R] The modification timestamp stored on the card is Japan time (UTC+9):
the card shows 06:56 on 2026-12-06, i.e. 21:56 UTC, two minutes before PCSX2 closed the file
(file mtime 21:58 UTC). The app converts it to the local time zone.

## GUI-2 — launcher from the desktop app (2026-12-06)

Test profile `C:\RGS-Test\gui-test` (slot 1: folder card with the Syberia II save, slot 2: raw
card copied from Phase 0), `[GameList] Paths = D:\RetroGames\PlayStation 2`.

| Step | Result |
|---|---|
| PCSX2 2.8.2 started once without a game, closed via its window | Wrote `cache/gamelist.cache`: signature `0x45434C47`, version 34 |
| `rgs saves` | [R] Cache parsed, 18 entries; both saves resolved to `Syberia II.chd` via serial SLES-52831 (source: PCSX2 game list) |
| App: "Spielen" on the folder-card save | Pre-launch backup (nothing new), PCSX2 started with `-datapath … -batch -- …\Syberia II.chd`; progress banner shown |
| User loaded the save in the game, then quit PCSX2 | App: "Syberia II beendet. 1 Spielstand wurde neu gesichert." New version #5 (`after session`) of `BESLES-52831syberia2` |
| `rgs verify` | 5 snapshots, 10 blobs, all OK |

[R] The launcher finds the game image through PCSX2's own game list (CHD included) and runs the
same guarded session as `rgs launch` from the GUI.

## GUI-3 — games page: start a game without a save, first save appears (2026-12-06)

Same test profile as GUI-2. The games page lists the 18 PS2 discs from PCSX2's game list;
"Syberia" (SLES-51393) had no save on any card.

| Step | Result |
|---|---|
| Two user sessions meant for Syberia | PCSX2 log: `isoFile open ok: …\Syberia II.chd` both times — the adjacent "Syberia II" row was clicked. First: nothing changed ("An den Spielständen hat sich nichts geändert"). Second: PCSX2 saved to slot 1, app created version #6 (`after session`) of `BESLES-52831syberia2` |
| Cross-check: "Spielen" in the "Syberia" row | PCSX2 log: `isoFile open ok: …\Syberia.chd`, `Serial: SLES-51393`, `FolderMcd: Indexing slot 0 with filter "SLES-51393"` — row → serial → image mapping correct |
| User created a save in Syberia, quit PCSX2 | New save `BESLES-51393syberia1` (title "Syberia") on `RgsSlot1-Folder.ps2`, resolved to `Syberia.chd`; version #7 (`after session`) created automatically |
| `rgs verify` | 7 snapshots, 16 blobs, all OK |

[R] A game without any save can be started from the games page; the first save it writes appears
in the list and is backed up by the post-session backup without user action.

Note (UX): similarly named games sit next to each other in the list; the session banner and the
end-of-session message name the started game, which made the mix-up visible.

## GUI-4 — first-run setup, settings, about, log (2026-12-06)

App started without location options, with an empty state folder and
`--default-data-root C:\RGS-Test\gui-test\PCSX2` standing in for PCSX2's standard folder (the
real data root was not touched).

| Step | Result |
|---|---|
| First start | Welcome screen; "Standardordner von PCSX2" = test profile, "2 Speicherkarten gefunden"; toolbar backup disabled; nothing written to the profile |
| "Diesen Ordner verwenden" with first backup ticked | Choice stored in the state database; overview loaded; "4 neue Versionen gesichert" |
| Einstellungen | Data folder, PCSX2 program, backup location (8,4 MB), log file shown; "Ändern…" opens the folder choice, "Abbrechen" returns unchanged |
| Über | Version 0.1.0, AGPL notice, source note, third-party notices (248 crates) shown in a scrollable sheet |
| Log file | `started`, `PCSX2 data folder set: Default -> C:\RGS-Test\gui-test\PCSX2`, `backup: 4 new version(s), 0 failed` |

Not covered yet: "Anderen Ordner wählen…" through the native folder dialog (logic unit-tested in
`rgs-app::setup`), the installer itself.

## GUI-5 — start options and Windows installer (2026-12-06)

| Step | Result |
|---|---|
| Einstellungen › Spielstart: "Im Vollbild starten" on | Stored; log `PCSX2 start options: ["-fullscreen"]`; passed to PCSX2 on the next "Spielen" (unit-tested in `launch_options_to_args`, not yet run with a game) |
| Extra option `-datapath C:\x` | Refused: "Die Option -datapath ist nicht erlaubt …"; stored options unchanged |
| `cargo tauri build` (tauri-cli 2.13.0) | Release build and `target/release/bundle/nsis/RetroGameSync_0.1.0_x64-setup.exe` (3.08 MiB); NSIS 3.13 and nsis_tauri_utils 0.6.1 downloaded and hash-checked by the CLI |
| Silent install (`/S`) | Exit code 0; per-user install to `%LOCALAPPDATA%\RetroGameSync` (`retrogamesync.exe`, `uninstall.exe`); Start-menu and desktop shortcuts |
| Installed app with `--state <scratch> --default-data-root <test profile>` | Starts, writes the log, creates its state database (UI loaded). The window could not be inspected by screenshot in this session |

[V] Uninstaller (tauri-bundler 2.11.0 `installer.nsi`): deletes only its own files and removes
`$INSTDIR` only if empty (lines 565–599); "delete app data" removes `$APPDATA`/`$LOCALAPPDATA\
org.retrogamesync.desktop` (WebView data, lines 649–662). Backups in
`%LOCALAPPDATA%\RetroGameSync\store` and `state.db` are therefore kept on uninstall — but they share
the folder with the program files.