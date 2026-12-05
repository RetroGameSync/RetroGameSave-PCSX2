# ADR-0001: License AGPL-3.0-or-later

- Status: **Accepted**
- Date: 2026-12-05
- Deciders: project owner (decided in the project brief)

## Context

RetroGameSync must stay open source for good. Everything needed to run it independently must be
public, including the server, the web UI and the self-hosting setup. A hosted service run by a third
party must not be able to keep server-side modifications closed.

## Decision

All RetroGameSync code is licensed **AGPL-3.0-or-later**.

## Consequences

- Network use of a modified server triggers the obligation to offer the source (AGPLv3 §13).
- **GPL-3.0(+) code**, for example from PCSX2, may legally be combined with it (GPLv3 §13 /
  AGPLv3 §13). Project policy is still to reimplement formats and not copy code
  (architecture-proposal §10).
- **Dependencies** must be AGPL-compatible. Permissive licenses (MIT, Apache-2.0, BSD, ISC, Zlib) and
  (L)GPLv3 are fine. **GPL-2.0-only is not compatible.** Every dependency is recorded in
  `docs/dependencies.md`.
- **Native console clients** (3DS, Vita homebrew) are also AGPL. Their SDK licenses must be checked
  before Phase 4.
