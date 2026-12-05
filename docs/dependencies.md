# External dependencies and licenses

Every external dependency is listed here with its license and an AGPL-3.0-or-later compatibility
verdict (ADR-0001), including tools and reference material.

Add an entry **before** a dependency is introduced.

## Runtime / library dependencies (shipped or linked)

Direct dependencies (declared in the workspace `Cargo.toml`):

| Crate | Version req | License | Used by | Purpose | Compatible |
|---|---|---|---|---|---|
| `sha2` (RustCrypto) | 0.10 | MIT OR Apache-2.0 | rgs-core | SHA-256 content hashes | Yes |
| `serde` (+ `derive`) | 1 | MIT OR Apache-2.0 | all crates | Serialization of reports/manifests | Yes |
| `serde_json` | 1 | MIT OR Apache-2.0 | rgs-cli | `rgs scan --json` output | Yes |
| `dirs` | 6 | MIT OR Apache-2.0 | rgs-pcsx2, rgs-cli | OS default folders (Windows Known Folder "Documents", local app data) | Yes |
| `rusqlite` (`bundled`, no default features) | 0.43 | MIT | rgs-core | Local state database (plan §4.3). Requires Rust ≥ 1.89 | Yes |
| SQLite (C library, compiled in via `libsqlite3-sys` `bundled`) | 3.x | Public domain | rgs-core | Database engine | Yes. Compiled with the MSVC/system C compiler at build time |

Transitive dependencies (from `Cargo.lock`) are listed in the generated table below.

<!-- transitive:begin -->
Resolved from `Cargo.lock` on 2026-12-05 (`cargo metadata`). Some crates are only compiled for
certain targets (e.g. `libredox`/`redox_users` on Redox, `windows-sys` on Windows) but are listed
because they appear in the lock file.

| Crate | Version | License | Compatible / note |
|---|---|---|---|
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | Yes (via `rusqlite`) |
| `block-buffer` | 0.10.4 | MIT OR Apache-2.0 | Yes |
| `cc` | 1.13.0 | MIT OR Apache-2.0 | Yes (build-time only; compiles bundled SQLite) |
| `fallible-iterator` | 0.3.0 | MIT OR Apache-2.0 | Yes |
| `fallible-streaming-iterator` | 0.1.9 | MIT OR Apache-2.0 | Yes |
| `find-msvc-tools` | 0.1.17 | MIT OR Apache-2.0 | Yes (build-time only) |
| `libsqlite3-sys` | 0.40.0 | MIT (bundled SQLite source: public domain) | Yes |
| `pkg-config` | 0.3.34 | MIT OR Apache-2.0 | Yes (build-time only) |
| `rusqlite` | 0.43.0 | MIT | Yes |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | Yes (build-time only) |
| `smallvec` | 1.16.6 | MIT OR Apache-2.0 | Yes |
| `vcpkg` | 0.2.15 | MIT OR Apache-2.0 | Yes (build-time only) |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | Yes |
| `cpufeatures` | 0.2.17 | MIT OR Apache-2.0 | Yes |
| `crypto-common` | 0.1.7 | MIT OR Apache-2.0 | Yes |
| `digest` | 0.10.7 | MIT OR Apache-2.0 | Yes |
| `dirs-sys` | 0.5.0 | MIT OR Apache-2.0 | Yes |
| `generic-array` | 0.14.7 | MIT | Yes |
| `itoa` | 1.0.19 | MIT OR Apache-2.0 | Yes |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | Yes |
| `libredox` | 0.1.25 | MIT | Yes |
| `memchr` | 2.8.3 | Unlicense OR MIT | Yes |
| `option-ext` | 0.2.0 | MPL-2.0 | Yes: file-level copyleft; MPL-2.0 §3.3 permits combination with (A)GPL. Used unmodified; source available via crates.io. Must be named in third-party notices of binary releases |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | Yes (build-time only) |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | Yes (build-time only) |
| `redox_users` | 0.5.3 | MIT | Yes |
| `serde_core` | 1.0.229 | MIT OR Apache-2.0 | Yes |
| `serde_derive` | 1.0.229 | MIT OR Apache-2.0 | Yes (build-time only) |
| `syn` | 3.0.10 | MIT OR Apache-2.0 | Yes (build-time only) |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | Yes |
| `thiserror-impl` | 2.0.21 | MIT OR Apache-2.0 | Yes (build-time only) |
| `typenum` | 1.20.1 | MIT OR Apache-2.0 | Yes |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | Yes (build-time only) |
| `version_check` | 0.9.5 | MIT OR Apache-2.0 | Yes (build-time only) |
| `windows-link` | 0.101.0 | MIT OR Apache-2.0 | Yes |
| `windows-sys` | 0.101.0 | MIT OR Apache-2.0 | Yes |
| `zmij` | 1.0.23 | MIT | Yes (used by `serde_json`) |

Before the first binary release: generate a third-party notices file (license texts of all
crates above) and re-run this check; consider `cargo-deny` to enforce an allow-list in CI.
<!-- transitive:end -->

## Development tools (not redistributed)

| Tool | Version | License | Use | Compatible / note |
|---|---|---|---|---|
| Rust toolchain (rustc, cargo, std) via rustup | rustup 1.29.3, rustc 1.100.1 | MIT OR Apache-2.0 | Compiler and build | Yes. `std` is linked into binaries under MIT/Apache-2.0 |
| Visual Studio Build Tools 2026 (MSVC linker, Windows SDK) | 18.x | Microsoft proprietary license terms | Windows linker (ADR-0002) | Dev-only, not redistributed. Not required for Linux/macOS builds |
| Windows PowerShell 5.1 | OS component | Microsoft | Phase 0 harness | Dev/test only |
| git | system install | GPL-2.0-only | Version control | Tool only, not linked |

## Reference material (read, not copied)

| Item | License | Use |
|---|---|---|
| PCSX2 source (`../PCSX2`) | GPL-3.0-or-later (mostly; see AP §10) | Format and behaviour analysis. No code copied |
| PCSX2 2.8.2 binary | GPL-3.0-or-later | Runtime validation target (Phase 0) |
| `GameIndex.yaml` (PCSX2) | Repository license (GPL), presumed | Possible runtime lookup from the user's install. Not bundled |

## Project texts

| Item | Source | License / note |
|---|---|---|
| `LICENSE` (AGPL-3.0 full text) | https://www.gnu.org/licenses/agpl-3.0.txt, fetched 2026-12-05, SHA-256 `0d96a4ff68ad6d4b6f1f30f713b18d5184912ba8dd389f86aa7710db079abcb0` | Verbatim copying permitted by the FSF; unmodified |
| Contributor Covenant 2.1 | Adopted by reference in `CODE_OF_CONDUCT.md` (not copied) | CC BY 4.0 |

## Test data

| Item | Source | License / note |
|---|---|---|
| PS2 BIOS | User's own console dump | Proprietary (Sony). Never committed, uploaded or logged |
| Test game / homebrew | TBD | To be checked before use |
