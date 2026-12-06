// SPDX-License-Identifier: AGPL-3.0-or-later
//! RetroGameSync core. Emulator-independent.
//!
//! Phase 1 M3 scope: content hashing, unit manifests, the content-addressed snapshot store,
//! the SQLite state database and change detection. Restore and conflict handling follow in M4
//! (plan-phase0-phase1.md §4.6).

pub mod conflict;
pub mod db;
pub mod hash;
pub mod manifest;
pub mod restore;
pub mod session;
pub mod snapshot;
pub mod store;
pub mod time;

pub use hash::{sha256_file, Sha256Hex};
pub use manifest::{FileEntry, UnitManifest};
