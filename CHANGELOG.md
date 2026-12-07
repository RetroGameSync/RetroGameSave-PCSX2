# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); the project uses
[Semantic Versioning](https://semver.org/) once releases start.

## [Unreleased]

### Added

- Phase 0: PCSX2 architecture analysis and runtime validation harness with results.
- `rgs scan`: PCSX2 data root, settings, slot and card discovery; save units and findings.
- Content-addressed snapshot store and SQLite state database; `rgs status`, `snapshot`,
  `history`, `verify`.
- Journaled restore with pre-backup, verification and crash recovery; `rgs restore`, `export`,
  `recover`; three-way conflict detection.
- Session lock and PCSX2 quiescence gate; `rgs launch` (launcher mode) and `rgs watch` (passive
  mode skeleton).
- Crash-leftover handling for no-ECC cards (`.binx`/`.mc2x`): automatic backup, launch blocking,
  `rgs orphan --convert/--discard`.
- Open-source project files (LICENSE, README, CONTRIBUTING, SECURITY, CODE_OF_CONDUCT, AGENTS).
- Desktop app (Tauri 2, German UI): cards, saves, versions, backup, restore, launcher, games page.
- Windows beta preparation (ADR-0005): first-run folder setup, Settings and About pages, log file,
  third-party license notices, German user guide, NSIS installer configuration; PCSX2 start
  options (full screen, fast boot, Big Picture, extra options with a deny-list).
- About page links to the public source repository.
- Optional server sync, step 1 (ADR-0006): `rgs server pair/status/push/unpair`, new crate
  `rgs-remote` (HTTPS via the system TLS and trust store, Ed25519 device key, short-lived tokens),
  state database v4 (`remote_server`, `remote_units`). Uploads after `rgs launch` and `rgs watch`
  backups when paired; conflicts are kept next to the server's head, never overwritten.
- Server sync, step 2 (ADR-0006): `rgs server pull [--yes]` and `rgs server auto-pull on|off`
  (before `launch`, default off). Downloads are size- and hash-checked before they enter the
  store and applied through the guarded restore (`execute_restore_if_unchanged`): never over a
  save that changed after the decision.
- GitHub Actions workflows (CI, Windows installer artifact, draft release for `v*` tags); `rustfmt.toml` and a one-time
  formatting pass over the workspace.

### Fixed

- Desktop app on Windows: no console window flashes up when the app checks whether PCSX2 is
  running (found in `v0.1.0-beta.1`).
