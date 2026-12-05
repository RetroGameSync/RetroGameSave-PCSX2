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
