# Contributing to RetroGameSync

Thank you for helping. This project handles people's game saves, so correctness and safety come
before features.

## Ground rules

1. **Save safety is non-negotiable.** Every change must respect the rules in the README
   ("Safety first"). Never overwrite without a verified backup, never auto-delete the only
   version, never touch memory cards while the emulator runs, use content hashes (not mtimes),
   keep both versions on conflict, never merge binary data.
2. **Tests for every safety-critical function.** Changes to the store, database, restore,
   recovery, conflict or gate code need automated tests, including failure and crash cases.
3. **No third-party code without a license review.** PCSX2 is GPL-3.0-or-later; project policy is
   to reimplement formats from documentation and analysis, not to copy code. Cite the PCSX2 file
   and function you analysed.
4. **Every dependency is registered.** Add new crates, tools or data sources to
   [docs/dependencies.md](docs/dependencies.md) with their license *before* using them.
5. **Architecture decisions are written down** as ADRs in [docs/adr/](docs/adr/).
6. **Never commit BIOS files, game images, or other proprietary console data.** Test cards must be
   generated synthetically or come from your own homebrew/test saves.
7. **Test against isolated profiles only** (e.g. `pcsx2-qt -datapath <test dir>`), never against
   your real emulator data.

## Development

```
cargo fmt
cargo clippy --workspace
cargo test --workspace
```

- Rust 1.89+; on Windows the MSVC toolchain.
- Every source file starts with `// SPDX-License-Identifier: AGPL-3.0-or-later`.
- Keep emulator-specific logic in the adapter crate (`rgs-pcsx2`); `rgs-core` must stay
  emulator-independent.
- Label technical claims about emulators: [V] verified in source, [I] inferred, [R] confirmed at
  runtime.

## Reporting emulator bugs

If you think you found a bug in PCSX2 (or another emulator), confirm it reproducibly first and
discuss it in an issue here before reporting it upstream.

## Licensing of contributions

By contributing you agree that your contribution is licensed under the
AGPL-3.0-or-later, the license of this project. Whether a Developer Certificate of Origin sign-off
will be required is not decided yet.
