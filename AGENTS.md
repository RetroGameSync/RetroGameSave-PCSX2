# Instructions for AI coding agents

These rules apply to any AI agent working in this repository. `CLAUDE.md` contains the full
project context; this file is the tool-neutral summary.

## Must

- Follow the save-safety rules (README "Safety first", CONTRIBUTING "Ground rules"). Never weaken
  a backup, verification, gate or journal step to make something easier.
- Add or update automated tests for every change to safety-critical code
  (`rgs-core`: store, db, snapshot, restore, session; `rgs-pcsx2`: discover, validate, format).
- Register every new dependency with its license in `docs/dependencies.md` before adding it.
- Record architecture decisions as ADRs in `docs/adr/`.
- Cite the PCSX2 source file and function for every claim about PCSX2 behaviour, and label it
  [V] verified in source, [I] inferred, or [R] confirmed at runtime.
- Start new source files with `// SPDX-License-Identifier: AGPL-3.0-or-later`.

## Must not

- Modify, build or generate files in the PCSX2 source tree; it is a read-only reference.
- Copy code from PCSX2 or other projects without a license review; reimplement instead.
- Run tests against a user's real emulator data. Use isolated test profiles
  (`pcsx2-qt -datapath <test dir>`) and synthetic or homebrew test cards.
- Commit BIOS files, game images, memory cards with commercial game data, or other proprietary
  console data.
- Report suspected emulator bugs upstream without a reproducible confirmation and the
  maintainers' approval.
- Make irreversible decisions about licensing, third-party saves or external infrastructure
  without asking the maintainers.

## Checks before finishing

```
cargo build --workspace
cargo test --workspace
```
