# ADR-0003: Local snapshot store and state database

- **Status:** Accepted for Phase 1 (local PoC); revisit before Phase 2 (server sync)
- **Date:** 2026-12-05

## Context

Every overwrite must be preceded by a restorable backup, the only version of a save must never be
deleted automatically, and integrity must be checked with cryptographic hashes (CLAUDE.md, binding
save-safety rules). Phase 0 showed that mtimes are useless as change signals (T2) and that PCSX2
writes cards in place without atomic renames (AP §2.3), so we need our own durable copies.

## Decision

1. **Content-addressed blob store** at `<state>/store/objects/sha256/<aa>/<hash>`.
   - Blob = exact bytes of one file. Name = SHA-256 of those bytes.
   - Write: copy into `<state>/store/tmp/` while hashing → `fsync` → rename → directory `fsync`
     (Unix). Objects are marked read-only.
   - An existing object is re-verified before deduplication; a corrupt one is replaced by the
     freshly verified bytes.
   - Reads verify the hash before returning data.
   - **No delete operation exists** in Phase 1. Garbage collection comes later and must never
     remove a unit's latest version or any version referenced as base/head.
2. **State database**: SQLite (`rusqlite`, bundled SQLite), WAL, `synchronous=FULL`,
   `foreign_keys=ON`, schema version in `PRAGMA user_version`; a newer schema is refused.
   - `profiles` (adapter + absolute data root), `units`, `snapshots` (manifest JSON, unit hash,
     reason, time; never updated or deleted), `events` (append-only audit log).
3. **Snapshot protocol**: copy all files into the store (hashing the copied bytes) → re-hash the
   source → if anything differs, reject as *unstable* and record nothing → otherwise insert the
   snapshot row and move the unit's head in one transaction. A crash before the commit leaves
   only unreferenced blobs, which are harmless.
4. **Change detection** compares the unit hash on disk with the head snapshot's unit hash only.
   For raw PS2 images, a change limited to `0x210..0x218` is *reported* as "checksum only" but
   still treated as a new version (Phase 0 T2: no checksum-only change has been observed).
5. Snapshots are refused while a PCSX2 process is running (provisional name-based check until
   the M5 quiescence gate).

## Consequences

- Storage grows with every distinct version (deduplicated per file). Acceptable for memory card
  sizes (8 MiB raw images, ~100 KiB folder saves); GC policy is a later decision.
- The store is plain files + one SQLite file, so it can be inspected and backed up with ordinary
  tools, and `rgs verify` can re-check everything.
- Windows: directory `fsync` is not available through `std`; we rely on NTFS metadata journaling
  for the rename [I]. To be revisited if power-loss tests show a gap.
