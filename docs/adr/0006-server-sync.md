# ADR-0006: Optional sync with a self-hosted RetroGameSync server

- **Status:** Accepted (decided with the project owner, 2026-12-07: "Ich würde B machen", i.e.
  convert the client in this repository step by step, upload first)
- **Date:** 2026-12-07

## Context

Phase 1 ends with a working local client: verified snapshots, journaled restores, three-way
conflict detection (`rgs_core::conflict::decide`) and a guarded launcher. The open-core server
(`RetroGameSync/RetroGameSync-Server`, AGPL-3.0-or-later, self-hosted) now exists: accounts,
devices paired by code, Ed25519 device authentication, content-addressed blobs, versioned units
with compare-and-swap commits, retention, limits, export and a dashboard. Its unit hash is
byte-identical to `rgs-core::manifest` (verified with both implementations).

This starts Phase 2. The server stays optional: local-only use must keep working unchanged, and
the client must never contact a server the user did not pair with.

## Decision

1. **New crate `rgs-remote`.** HTTP, pairing, device authentication and upload live here.
   `rgs-core` stays free of networking. The crate only *reads* the local snapshot store and writes
   sync bookkeeping to the state database; it never writes into a PCSX2 folder.
2. **Wire types from the server repository.** `rgs-protocol` is a git dependency pinned to a commit
   of the server repository, so both sides compile against the same types. A wire manifest is
   rebuilt from the local one and must produce the same unit hash, or nothing is sent.
3. **HTTP client:** `ureq` 3, blocking (like the rest of the core), with `native-tls`: the
   operating system's TLS library and **trust store** (SChannel on Windows). A self-hosted server
   with a certificate from the user's own CA works once that CA is trusted by Windows; no CA bundle
   is shipped. Plain `http://` is accepted only for this machine (`localhost`, `127.0.0.0/8`,
   `[::1]`); everything else must be HTTPS. Redirects are not followed.
4. **Pairing (server ADR-0003):** `rgs server pair <url>` generates a new Ed25519 key, registers
   its public key and shows the single-use code **on this device**; the user enters it in the
   dashboard. Only after the server confirms is the private key written (state folder,
   `server-device.key`, owner-only on Unix; per-user local app data on Windows) and the pairing
   stored (`remote_server`, at most one server per state folder). Tokens are short-lived (1 h),
   held in memory only, never logged. A revoked device gets a clear error and must pair again.
5. **Sync state (state database v4):** `remote_units` maps a local unit to the server's unit and
   the server version that equals the local base (`units.base_snapshot`, unused until now).
   `mark_synced` updates both in one transaction. Unpairing clears all of it and deletes the key;
   local versions are never touched.
6. **Step 1: upload only.** For every unit with a local version the existing three-way decision
   runs with base = last agreed version, local = head snapshot, remote = server head:
   - `PushLocal`: upload missing blobs (bytes read from the verified store), commit with the base
     version (compare-and-swap). If the server moved in between (409), the version is kept next to
     the server's head instead (`keep_both`).
   - `Conflict`: commit with `keep_both`. The server stores it as an open conflict; its head never
     moves. The same content is not sent again until the user decides.
   - `PullRemote`: reported ("server has a newer version"); nothing is downloaded yet.
   - `LocalDeleted` / `RemoteDeleted`: reported; deletions are never propagated.
   Uploads run after each `rgs launch` session and each `rgs watch` backup when paired, and on
   demand with `rgs server push`. A failed upload never affects the local backup.
7. **Step 2: download (pull), added 2026-12-07 on the owner's request.** Only units where the
   server changed and this device did not (`PullRemote`) are taken over; conflicts, deletions and
   crash leftovers never are. Three phases:
   1. *Plan* against the local heads (with `--yes` and before a launch, a backup runs first, so
      the heads describe what is on disk).
   2. *Fetch:* download the manifest and every missing blob; each blob is size- and SHA-256-checked
      before it gets its content address in the local store (`Store::put_bytes`), the unit hash is
      recomputed, and the version is recorded as a snapshot **without** becoming the head
      (`insert_snapshot_detached`). Nothing outside the store changes; damaged data is refused.
   3. *Apply* with `rgs_app::execute_restore_if_unchanged`: the normal restore (session lock,
      PCSX2 gate, recovery, blockers, pre-backup, staging, validation, journaled swap, verification)
      plus one check under the lock: the unit on disk must still have the content the decision was
      based on (or still be absent). A save made in between is never replaced; it becomes a
      conflict at the next upload. Only after a verified restore does the version become the base.
   `rgs server pull` shows the plan and applies it with `--yes`. `rgs server auto-pull on` does the
   same before `rgs launch` starts PCSX2 (default off). If the server cannot be reached, the game
   starts with the saves on this computer; any divergence is kept as a conflict later.
8. **Tests:** the end-to-end tests start the real server in-process (`rgs-server` as a pinned
   test-only dependency) on 127.0.0.1 and use generated save data only. The pull tests use two
   simulated computers with their own PCSX2 data folders and apply versions through the real
   guarded restore (new card, changed card, local change between decision and restore, damaged
   blob on the server).

## Later steps (separate decisions or ADR updates)

- **Automatic pull** by default once the opt-in has been used for a while; pull in `rgs watch`
  (not possible while PCSX2 runs, so only between sessions).
- **Conflict decisions in the app** ("keep this device's", "take the server's", "keep both").
- **Desktop app:** pairing dialog and sync status. This adds `rgs-remote` to the app, so the
  third-party notices (`tools/third-party-notices.ps1`, Windows) must be regenerated in the same
  change. Until then the app is unchanged.
- **Remote launch:** off by default, enabled on the device only, allowlist of locally registered
  games, results reported to the server's audit log.

## Consequences

- New direct dependencies (registered in `docs/dependencies.md`): `ureq`, `native-tls` (via ureq),
  `ed25519-dalek` (BSD-3-Clause, notice required), `base64`, `getrandom`, `rgs-protocol`.
- The CLI binary contains a TLS client. It is inert unless the user pairs.
- A unit is identified on the server by `(adapter, card_id, unit_key)`. Two devices with a card of
  the same name share that unit; different content becomes an open conflict, never an overwrite.
- One server per state folder. Pairing with another server requires unpairing first, so sync state
  of one server can never be applied to another.
