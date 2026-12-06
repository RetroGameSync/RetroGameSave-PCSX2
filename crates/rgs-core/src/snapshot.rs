// SPDX-License-Identifier: AGPL-3.0-or-later
//! Change detection and snapshot creation (plan M3).
//!
//! - Change detection compares the SHA-256 unit hash of the files on disk with the unit's head
//!   snapshot. Timestamps are never consulted (Phase 0 T2: PCSX2 touches raw cards on close
//!   without changing them).
//! - A snapshot copies every file into the [`Store`] (hash taken over the bytes copied), then
//!   re-hashes the source. If the source changed in between, the snapshot is rejected as
//!   unstable and no version is recorded. Only after all blobs are durable is the database row
//!   written, in one transaction.

use crate::db::{DbError, SnapshotRow, StateDb};
use crate::hash::Sha256Hex;
use crate::manifest::{FileEntry, UnitManifest};
use crate::store::Store;
use rgs_adapter_api::SaveUnit;
use serde::Serialize;
use std::fmt;
use std::io;

#[derive(Debug)]
pub enum CoreError {
    Io(io::Error),
    Db(DbError),
    /// The unit changed while it was being read; nothing was recorded.
    Unstable(String),
    /// A safety rule prevented the operation; local data is unchanged.
    Refused(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Io(e) => write!(f, "I/O error: {e}"),
            CoreError::Db(e) => write!(f, "state database error: {e}"),
            CoreError::Unstable(m) => write!(f, "unit is not stable: {m}"),
            CoreError::Refused(m) => write!(f, "refused: {m}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<io::Error> for CoreError {
    fn from(e: io::Error) -> Self {
        CoreError::Io(e)
    }
}
impl From<DbError> for CoreError {
    fn from(e: DbError) -> Self {
        CoreError::Db(e)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status", content = "detail")]
pub enum UnitStatus {
    /// Never snapshotted.
    New,
    /// Content identical to the head snapshot.
    Unchanged,
    /// Content differs from the head snapshot.
    Changed,
    /// Could not be read consistently (e.g. being written, size changed during hashing).
    Unreadable(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct Assessment {
    pub unit_id: i64,
    pub status: UnitStatus,
    pub current_hash: Option<Sha256Hex>,
    pub head: Option<SnapshotRow>,
}

/// Compares the unit on disk with its head snapshot. Records the unit as seen; reads only from disk.
pub fn assess(db: &StateDb, profile_id: i64, unit: &SaveUnit) -> Result<Assessment, CoreError> {
    let unit_id = db.touch_unit(profile_id, unit)?;
    let head = db.head(unit_id)?;
    let (status, current_hash) = match UnitManifest::compute(unit) {
        Err(e) => (UnitStatus::Unreadable(e.to_string()), None),
        Ok(m) => {
            let st = match &head {
                None => UnitStatus::New,
                Some(h) if h.unit_hash == m.unit_hash => UnitStatus::Unchanged,
                Some(_) => UnitStatus::Changed,
            };
            (st, Some(m.unit_hash))
        }
    };
    Ok(Assessment { unit_id, status, current_hash, head })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum SnapshotOutcome {
    /// A new version was recorded.
    Created { snapshot_id: i64, unit_hash: Sha256Hex },
    /// The head snapshot already has this content; nothing recorded.
    AlreadyCurrent { snapshot_id: i64 },
}

/// Copies the unit into the store and records it as a new head snapshot if its content is new.
pub fn snapshot_unit(db: &mut StateDb, store: &Store, profile_id: i64, unit: &SaveUnit, reason: &str) -> Result<SnapshotOutcome, CoreError> {
    let unit_id = db.touch_unit(profile_id, unit)?;
    let mut copied = Vec::with_capacity(unit.files.len());
    for f in &unit.files {
        let path = unit.root.join(f.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
        let (sha256, size) = store.put_file(&path)?;
        copied.push(FileEntry { rel_path: f.rel_path.clone(), size, sha256 });
    }
    let copied = UnitManifest::from_entries(copied);
    // Second read: the source must still have exactly the content we stored.
    let after = UnitManifest::compute(unit).map_err(|e| CoreError::Unstable(e.to_string()))?;
    if after != copied {
        let detail = format!("{}::{} changed while it was being copied", unit.card_id, unit.unit_key);
        db.log_event("snapshot_rejected", Some(unit_id), &detail)?;
        return Err(CoreError::Unstable(detail));
    }
    if let Some(h) = db.head(unit_id)? {
        if h.unit_hash == copied.unit_hash {
            return Ok(SnapshotOutcome::AlreadyCurrent { snapshot_id: h.id });
        }
    }
    let snapshot_id = db.insert_snapshot(unit_id, &copied, reason)?;
    Ok(SnapshotOutcome::Created { snapshot_id, unit_hash: copied.unit_hash })
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifyProblem {
    pub snapshot_id: i64,
    pub rel_path: Option<String>,
    pub problem: String,
}

/// Verifies every snapshot: manifest consistency and every referenced blob's hash.
pub fn verify_all(db: &StateDb, store: &Store) -> Result<(usize, usize, Vec<VerifyProblem>), CoreError> {
    use crate::store::ObjectState;
    let ids = db.all_snapshot_ids()?;
    let mut problems = Vec::new();
    let mut checked: std::collections::HashMap<Sha256Hex, ObjectState> = std::collections::HashMap::new();
    for &id in &ids {
        let m = match db.manifest(id) {
            Ok(m) => m,
            Err(e) => {
                problems.push(VerifyProblem { snapshot_id: id, rel_path: None, problem: e.to_string() });
                continue;
            }
        };
        for f in &m.files {
            let state = match checked.get(&f.sha256) {
                Some(s) => s.clone(),
                None => {
                    let s = store.check(&f.sha256)?;
                    checked.insert(f.sha256.clone(), s.clone());
                    s
                }
            };
            match state {
                ObjectState::Ok => {}
                ObjectState::Missing => {
                    problems.push(VerifyProblem { snapshot_id: id, rel_path: Some(f.rel_path.clone()), problem: format!("blob {} missing", f.sha256) })
                }
                ObjectState::Corrupt { actual } => problems.push(VerifyProblem {
                    snapshot_id: id,
                    rel_path: Some(f.rel_path.clone()),
                    problem: format!("blob {} corrupt (hashes to {actual})", f.sha256),
                }),
            }
        }
    }
    Ok((ids.len(), checked.len(), problems))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::TempDir;
    use rgs_adapter_api::{UnitFile, UnitKind};
    use std::fs;
    use std::path::Path;

    fn unit(root: &Path, files: &[(&str, &[u8])]) -> SaveUnit {
        for (p, data) in files {
            let full = root.join(p);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, data).unwrap();
        }
        SaveUnit {
            adapter: "test".into(),
            card_id: "Card.ps2".into(),
            unit_key: "SAVE".into(),
            kind: UnitKind::FolderSaveDir,
            root: root.to_path_buf(),
            files: files.iter().map(|(p, d)| UnitFile { rel_path: p.to_string(), size: d.len() as u64 }).collect(),
            game_hint: None,
        }
    }

    fn setup(tag: &str) -> (TempDir, StateDb, Store, i64) {
        let t = TempDir::new(tag);
        let db = StateDb::open(&t.0.join("state.db")).unwrap();
        let store = Store::open(t.0.join("store")).unwrap();
        let pid = db.profile_id("test", "root").unwrap();
        fs::create_dir_all(t.0.join("card")).unwrap();
        (t, db, store, pid)
    }

    #[test]
    fn new_then_unchanged_then_changed() {
        let (t, mut db, store, pid) = setup("lifecycle");
        let root = t.0.join("card");
        let u = unit(&root, &[("SAVE/data", b"v1"), ("SAVE/_pcsx2_index", b"{}")]);
        assert_eq!(assess(&db, pid, &u).unwrap().status, UnitStatus::New);

        let out = snapshot_unit(&mut db, &store, pid, &u, "test").unwrap();
        assert!(matches!(out, SnapshotOutcome::Created { .. }));
        assert_eq!(assess(&db, pid, &u).unwrap().status, UnitStatus::Unchanged);

        // Same content again: no new version.
        assert!(matches!(snapshot_unit(&mut db, &store, pid, &u, "test").unwrap(), SnapshotOutcome::AlreadyCurrent { .. }));

        let u2 = unit(&root, &[("SAVE/data", b"v2"), ("SAVE/_pcsx2_index", b"{}")]);
        assert_eq!(assess(&db, pid, &u2).unwrap().status, UnitStatus::Changed);
        snapshot_unit(&mut db, &store, pid, &u2, "test").unwrap();
        let uid = db.find_unit(pid, "Card.ps2", "SAVE").unwrap().unwrap();
        let snaps = db.snapshots(uid).unwrap();
        assert_eq!(snaps.len(), 2);
        // The old version stays restorable.
        let old = db.manifest(snaps[1].id).unwrap();
        let data = old.files.iter().find(|f| f.rel_path == "SAVE/data").unwrap();
        assert_eq!(store.read_verified(&data.sha256).unwrap(), b"v1");
    }

    #[test]
    fn mtime_only_change_is_unchanged() {
        // Phase 0 T2 [R]: PCSX2 rewrites raw cards on close without changing content.
        let (t, mut db, store, pid) = setup("mtime");
        let root = t.0.join("card");
        let u = unit(&root, &[("Card.ps2", b"image")]);
        snapshot_unit(&mut db, &store, pid, &u, "test").unwrap();
        let f = fs::OpenOptions::new().write(true).open(root.join("Card.ps2")).unwrap();
        f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(3600)).unwrap();
        drop(f);
        assert_eq!(assess(&db, pid, &u).unwrap().status, UnitStatus::Unchanged);
    }

    #[test]
    fn size_change_since_discovery_is_unreadable_and_not_snapshotted() {
        let (t, mut db, store, pid) = setup("unstable");
        let root = t.0.join("card");
        let u = unit(&root, &[("SAVE/data", b"v1")]);
        fs::write(root.join("SAVE/data"), b"longer content").unwrap(); // changed after discovery
        assert!(matches!(assess(&db, pid, &u).unwrap().status, UnitStatus::Unreadable(_)));
        assert!(matches!(snapshot_unit(&mut db, &store, pid, &u, "test"), Err(CoreError::Unstable(_))));
        let uid = db.find_unit(pid, "Card.ps2", "SAVE").unwrap().unwrap();
        assert!(db.snapshots(uid).unwrap().is_empty());
    }

    #[test]
    fn missing_source_file_records_nothing() {
        let (t, mut db, store, pid) = setup("missingsrc");
        let root = t.0.join("card");
        let u = unit(&root, &[("SAVE/a", b"1"), ("SAVE/b", b"2")]);
        fs::remove_file(root.join("SAVE/b")).unwrap();
        assert!(matches!(snapshot_unit(&mut db, &store, pid, &u, "test"), Err(CoreError::Io(_))));
        let uid = db.find_unit(pid, "Card.ps2", "SAVE").unwrap().unwrap();
        assert!(db.head(uid).unwrap().is_none());
    }

    #[test]
    fn verify_detects_corrupt_and_missing_blobs() {
        let (t, mut db, store, pid) = setup("verify");
        let root = t.0.join("card");
        let u = unit(&root, &[("SAVE/a", b"aaa"), ("SAVE/b", b"bbb")]);
        snapshot_unit(&mut db, &store, pid, &u, "test").unwrap();
        let (snaps, blobs, problems) = verify_all(&db, &store).unwrap();
        assert_eq!((snaps, blobs, problems.len()), (1, 2, 0));

        let a = store.object_path(&Sha256Hex::of_bytes(b"aaa"));
        let mut perm = fs::metadata(&a).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        fs::set_permissions(&a, perm).unwrap();
        fs::write(&a, b"aab").unwrap();
        let b = store.object_path(&Sha256Hex::of_bytes(b"bbb"));
        let mut perm = fs::metadata(&b).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        fs::set_permissions(&b, perm).unwrap();
        fs::remove_file(&b).unwrap();
        let (_, _, problems) = verify_all(&db, &store).unwrap();
        assert_eq!(problems.len(), 2);
    }

    #[test]
    fn database_persists_across_reopen() {
        let (t, mut db, store, pid) = setup("reopen");
        let root = t.0.join("card");
        let u = unit(&root, &[("SAVE/a", b"x")]);
        snapshot_unit(&mut db, &store, pid, &u, "test").unwrap();
        drop(db);
        let db = StateDb::open(&t.0.join("state.db")).unwrap();
        let pid2 = db.profile_id("test", "root").unwrap();
        assert_eq!(pid, pid2);
        assert_eq!(assess(&db, pid2, &u).unwrap().status, UnitStatus::Unchanged);
    }
}
