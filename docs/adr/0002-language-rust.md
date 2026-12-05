# ADR-0002: Rust for core, adapters, CLI (and later the server)

- Status: **Accepted**, including the Windows toolchain (`x86_64-pc-windows-msvc`).
- Date: 2026-12-05
- Deciders: project owner

## Context

The core does safety-critical file handling: atomic swaps, hashing, journaling and crash recovery.
It must ship as a dependency-free desktop binary for Windows, Linux and macOS. The Phase 2 server
should share the same API types.

## Decision

Use **Rust**, stable channel, installed with `rustup`, for:
- `rgs-core`, `rgs-adapter-api`, `rgs-pcsx2` and `rgs-cli`,
- and later the server (`axum`).

Native console clients (C homebrew) talk only to the documented HTTP API.

### Alternatives considered

- **Go:** simpler toolchain and static binaries, but a weaker type system for encoding invariants.
- **C#/.NET:** good desktop UI story, but a heavier runtime to distribute.

## Windows linker toolchain — decided 2026-12-05: MSVC

The project owner chose **`x86_64-pc-windows-msvc` with the Visual Studio Build Tools**.

Installed on the development machine:
- Visual Studio Build Tools 2026 (18.x) with the C++ workload (`Microsoft.VisualStudio.Workload.VCTools`,
  recommended components), via winget.
- rustup 1.29.3 with stable `rustc 1.100.1` as the default toolchain.
- Verified with a hello-world build.

The Build Tools are a **development-only** prerequisite under Microsoft's license terms. They are not
redistributed. End users of RetroGameSync binaries need nothing beyond the OS C runtime.
Contributors on Windows need either the Build Tools or the GNU target.

### Options considered

Rust on Windows needs a native linker. Neither the MSVC Build Tools nor MinGW is installed on the
development machine (checked 2026-12-05).

| Option | Pros | Cons |
|---|---|---|
| `x86_64-pc-windows-msvc` + Visual Studio Build Tools (C++ workload) | Rust's default, best-supported Windows target; C dependencies (e.g. bundled SQLite) compile out of the box | Several GB, admin install, Microsoft license terms |
| `x86_64-pc-windows-gnu` (rustup ships a self-contained linker) | No Visual Studio | Crates that compile C code (e.g. `rusqlite` with bundled SQLite) need an extra MinGW-w64 GCC (e.g. via MSYS2); less common on Windows |

The decision is recorded here once made.

## Consequences

- CI should build all three OSes.
- Every crate dependency is recorded with its license in `docs/dependencies.md` and checked for AGPL
  compatibility (ADR-0001).
