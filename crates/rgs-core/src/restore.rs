// SPDX-License-Identifier: AGPL-3.0-or-later
//! Restore of a stored version to its original location (plan M4, §4.4).
//!
//! Every unit occupies exactly one top-level entry below its root: a file (raw image, folder card
//! superblock) or a directory (folder card save directory). A restore replaces that entry as a
//! whole, never individual bytes or files:
//!
//! 1. **Gate**: the emulator must not be running (checked again before every rename).
//! 2. **Stage**: write the version's blobs (hash-verified on read) into
//!    `<staging_base>/<journal id>/new/<entry>`, `fsync` every file, re-hash the staged copy and
//!    let the adapter validate it. `staging_base` must be on the same volume as the target and
//!    must be ignored by the emulator (PCSX2: `<memcards>/.rgs-staging`).
//! 3. **Pre-backup**: snapshot the current local unit. If that fails, stop: local data unchanged.
//!    Unknown data at the target (not a discovered unit) is never replaced.
//! 4. **Swap** (journal state `swapping` committed first): rename current entry →
//!    `<staging>/old/<entry>`, then staged entry → target.
//! 5. **Verify** the target against the version's manifest; on mismatch roll back.
//! 6. Mark done, make the version the unit's head, remove the staging folder (the old content is
//!    safe in the store as the pre-backup, which is verified before anything is removed).
//!
//! [`recover`] completes or rolls back restores interrupted by a crash or power loss.

use crate::db::{JournalRow, StateDb};
use crate::manifest::UnitManifest;
use crate::snapshot::{snapshot_unit, CoreError, SnapshotOutcome};
use crate::store::{ObjectState, Store};
use rgs_adapter_api::{Finding, SaveUnit, Severity, UnitFile, UnitKind};
use serde::Serialize;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Emulator-specific services a restore needs.
pub trait RestoreEnv {
    /// `Ok` if the emulator is guaranteed not to touch the data right now.
    fn quiescent(&self) -> Result<(), String>;
    /// Validates a staged unit before activation (adapter rules, e.g. superblock format).
    fn validate(&self, staged: &SaveUnit) -> Vec<Finding>;
}

/// Test hook: stop at this point as if the process had crashed (no cleanup, no journal update).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultPoint {
    AfterStaging,
    AfterPreBackup,
    AfterMoveOld,
    AfterMoveNew,
}

pub struct RestoreRequest<'a> {
    pub profile_id: i64,
    pub snapshot_id: i64,
    /// The unit as it exists on disk now (from discovery), or `None` if it does not exist.
    pub current: Option<&'a SaveUnit>,
    /// Directory the unit's files are relative to.
    pub root: &'a Path,
    pub kind: UnitKind,
    pub adapter: &'a str,
    /// Staging base folder: same volume as `root`, ignored by the emulator.
    pub staging_base: &'a Path,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum RestoreOutcome {
    /// The local unit already has exactly this content; nothing was changed.
    AlreadyCurrent {
        pre_snapshot: Option<i64>,
    },
    Restored {
        journal_id: i64,
        pre_snapshot: Option<i64>,
    },
}

/// The single top-level entry all files of a manifest live in.
pub fn top_entry(m: &UnitManifest) -> Result<String, CoreError> {
    let mut top: Option<&str> = None;
    for f in &m.files {
        let first = f.rel_path.split('/').next().unwrap_or("");
        if first.is_empty() || first == "." || first == ".." || f.rel_path.split('/').any(|c| c.is_empty() || c == "..") {
            return Err(CoreError::Refused(format!("unsafe path in manifest: '{}'", f.rel_path)));
        }
        match top {
            None => top = Some(first),
            Some(t) if t == first => {}
            Some(t) => return Err(CoreError::Refused(format!("unit spans several top-level entries ('{t}', '{first}')"))),
        }
    }
    top.map(str::to_string).ok_or_else(|| CoreError::Refused("version has no files".into()))
}

fn native(rel: &str) -> PathBuf {
    rel.split('/').collect()
}

fn unit_at(root: &Path, m: &UnitManifest, template: &RestoreRequest<'_>, card_id: &str, unit_key: &str) -> SaveUnit {
    SaveUnit {
        adapter: template.adapter.to_string(),
        card_id: card_id.to_string(),
        unit_key: unit_key.to_string(),
        kind: template.kind,
        root: root.to_path_buf(),
        files: m.files.iter().map(|f| UnitFile { rel_path: f.rel_path.clone(), size: f.size }).collect(),
        game_hint: None,
    }
}

fn verify_at(root: &Path, m: &UnitManifest) -> Result<(), String> {
    let probe = SaveUnit {
        adapter: String::new(),
        card_id: String::new(),
        unit_key: String::new(),
        kind: UnitKind::RawImage,
        root: root.to_path_buf(),
        files: m.files.iter().map(|f| UnitFile { rel_path: f.rel_path.clone(), size: f.size }).collect(),
        game_hint: None,
    };
    let actual = UnitManifest::compute(&probe).map_err(|e| e.to_string())?;
    if actual.unit_hash != m.unit_hash {
        return Err(format!("content hash {} != expected {}", actual.unit_hash, m.unit_hash));
    }
    // Directory entries must not contain extra files either.
    let top = root.join(native(m.files[0].rel_path.split('/').next().unwrap_or("")));
    if top.is_dir() {
        let mut count = 0usize;
        count_files(&top, &mut count).map_err(|e| e.to_string())?;
        if count != m.files.len() {
            return Err(format!("{} contains {count} files, expected {}", top.display(), m.files.len()));
        }
    }
    Ok(())
}

fn count_files(dir: &Path, n: &mut usize) -> std::io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            count_files(&e.path(), n)?;
        } else {
            *n += 1;
        }
    }
    Ok(())
}

fn gate(env: &dyn RestoreEnv) -> Result<(), CoreError> {
    env.quiescent().map_err(|e| CoreError::Refused(format!("emulator not quiescent: {e}")))
}

fn crash(point: FaultPoint) -> CoreError {
    CoreError::Refused(format!("simulated crash at {point:?}"))
}

/// True if every blob of the snapshot is present and intact.
pub fn snapshot_intact(db: &StateDb, store: &Store, snapshot_id: i64) -> bool {
    match db.manifest(snapshot_id) {
        Ok(m) => m.files.iter().all(|f| matches!(store.check(&f.sha256), Ok(ObjectState::Ok))),
        Err(_) => false,
    }
}

/// Removes a staging folder, but only if any old content inside is safely in the store.
fn cleanup_staging(db: &StateDb, store: &Store, staging: &Path, pre_snapshot: Option<i64>) -> Result<(), String> {
    let old = staging.join("old");
    if old.exists() && !pre_snapshot.is_some_and(|p| snapshot_intact(db, store, p)) {
        return Err(format!("kept {} because the pre-restore backup could not be verified", staging.display()));
    }
    if staging.exists() {
        fs::remove_dir_all(staging).map_err(|e| format!("could not remove {}: {e}", staging.display()))?;
    }
    Ok(())
}

pub fn restore(
    db: &mut StateDb,
    store: &Store,
    env: &dyn RestoreEnv,
    req: &RestoreRequest<'_>,
    fault: Option<FaultPoint>,
) -> Result<RestoreOutcome, CoreError> {
    gate(env)?;
    let (unit_id, card_id, unit_key) =
        db.snapshot_unit_info(req.snapshot_id)?.ok_or_else(|| CoreError::Refused(format!("snapshot {} not found", req.snapshot_id)))?;
    if let Some(cur) = req.current {
        if cur.card_id != card_id || cur.unit_key != unit_key || cur.root != req.root {
            return Err(CoreError::Refused("current unit does not match the version's unit".into()));
        }
    }
    let m = db.manifest(req.snapshot_id)?;
    let top = top_entry(&m)?;
    let target = req.root.join(native(&top));
    if req.current.is_none() && fs::symlink_metadata(&target).is_ok() {
        return Err(CoreError::Refused(format!("{} exists but is not a known unit; refusing to replace unknown data", target.display())));
    }
    for f in &m.files {
        if store.check(&f.sha256)? != ObjectState::Ok {
            return Err(CoreError::Refused(format!("stored blob for '{}' is missing or corrupt", f.rel_path)));
        }
    }

    fs::create_dir_all(req.staging_base)?;
    let journal_id = db.journal_begin(unit_id, req.snapshot_id, &target.to_string_lossy(), "")?;
    let staging = req.staging_base.join(journal_id.to_string());
    stage_and_swap(db, store, env, req, fault, unit_id, journal_id, &m, &top, &target, &staging, &card_id, &unit_key)
}

#[allow(clippy::too_many_arguments)]
fn stage_and_swap(
    db: &mut StateDb,
    store: &Store,
    env: &dyn RestoreEnv,
    req: &RestoreRequest<'_>,
    fault: Option<FaultPoint>,
    unit_id: i64,
    journal_id: i64,
    m: &UnitManifest,
    top: &str,
    target: &Path,
    staging: &Path,
    card_id: &str,
    unit_key: &str,
) -> Result<RestoreOutcome, CoreError> {
    db.journal_set_staging(journal_id, &staging.to_string_lossy())?;
    let new_root = staging.join("new");
    let abort = |db: &StateDb, why: String| -> CoreError {
        let _ = fs::remove_dir_all(staging);
        let _ = db.journal_set(journal_id, "aborted", None, &why);
        CoreError::Refused(why)
    };

    // 2. Stage.
    for f in &m.files {
        let data = match store.read_verified(&f.sha256) {
            Ok(d) => d,
            Err(e) => return Err(abort(db, format!("reading stored '{}': {e}", f.rel_path))),
        };
        let p = new_root.join(native(&f.rel_path));
        let r = (|| {
            fs::create_dir_all(p.parent().expect("staged file has a parent"))?;
            let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&p)?;
            out.write_all(&data)?;
            out.sync_all()
        })();
        if let Err(e) = r {
            return Err(abort(db, format!("staging '{}': {e}", f.rel_path)));
        }
    }
    if let Err(e) = verify_at(&new_root, m) {
        return Err(abort(db, format!("staged copy failed verification: {e}")));
    }
    let staged_unit = unit_at(&new_root, m, req, card_id, unit_key);
    let blocking: Vec<String> = env.validate(&staged_unit).into_iter().filter(|f| f.severity == Severity::Error).map(|f| f.to_string()).collect();
    if !blocking.is_empty() {
        return Err(abort(db, format!("staged version rejected by validation: {}", blocking.join("; "))));
    }
    if fault == Some(FaultPoint::AfterStaging) {
        return Err(crash(FaultPoint::AfterStaging));
    }

    // 3. Pre-backup of the current local content.
    let mut pre_snapshot = None;
    if let Some(cur) = req.current {
        match snapshot_unit(db, store, req.profile_id, cur, &format!("pre-restore (restore {journal_id})")) {
            Ok(SnapshotOutcome::Created { snapshot_id, .. }) | Ok(SnapshotOutcome::AlreadyCurrent { snapshot_id }) => pre_snapshot = Some(snapshot_id),
            Err(e) => return Err(abort(db, format!("pre-restore backup failed, nothing changed: {e}"))),
        }
        let pre = db.snapshot(pre_snapshot.unwrap())?.expect("just recorded");
        if pre.unit_hash == m.unit_hash {
            let _ = fs::remove_dir_all(staging);
            db.journal_set(journal_id, "aborted", pre_snapshot, "already current")?;
            return Ok(RestoreOutcome::AlreadyCurrent { pre_snapshot });
        }
        if !snapshot_intact(db, store, pre.id) {
            return Err(abort(db, "pre-restore backup could not be verified, nothing changed".into()));
        }
    }
    if fault == Some(FaultPoint::AfterPreBackup) {
        return Err(crash(FaultPoint::AfterPreBackup));
    }

    // 4. Swap.
    if let Err(e) = gate(env) {
        return Err(abort(db, e.to_string()));
    }
    db.journal_set(journal_id, "swapping", pre_snapshot, "")?;
    let staged_entry = new_root.join(native(top));
    let old_entry = staging.join("old").join(native(top));
    let had_old = fs::symlink_metadata(target).is_ok();
    if had_old {
        fs::create_dir_all(staging.join("old"))?;
        if let Err(e) = fs::rename(target, &old_entry) {
            // Nothing moved yet.
            return Err(abort(db, format!("could not move current data aside: {e}")));
        }
    }
    if fault == Some(FaultPoint::AfterMoveOld) {
        return Err(crash(FaultPoint::AfterMoveOld));
    }
    let gate_again = gate(env);
    let moved_in = gate_again.as_ref().ok().map(|_| fs::rename(&staged_entry, target));
    match moved_in {
        Some(Ok(())) => {}
        other => {
            let why = match other {
                Some(Err(e)) => format!("could not move new data in: {e}"),
                _ => gate_again.err().map(|e| e.to_string()).unwrap_or_default(),
            };
            return Err(rollback(db, store, journal_id, target, &old_entry, had_old, staging, pre_snapshot, why));
        }
    }
    if fault == Some(FaultPoint::AfterMoveNew) {
        return Err(crash(FaultPoint::AfterMoveNew));
    }

    // 5. Verify in place.
    if let Err(e) = verify_at(req.root, m) {
        let failed = staging.join("failed");
        let _ = fs::create_dir_all(&failed);
        let _ = fs::rename(target, failed.join(native(top)));
        return Err(rollback(db, store, journal_id, target, &old_entry, had_old, staging, pre_snapshot, format!("restored data failed verification: {e}")));
    }

    // 6. Done.
    finish(db, store, journal_id, unit_id, req.snapshot_id, staging, pre_snapshot)?;
    Ok(RestoreOutcome::Restored { journal_id, pre_snapshot })
}

fn finish(db: &StateDb, store: &Store, journal_id: i64, unit_id: i64, snapshot_id: i64, staging: &Path, pre_snapshot: Option<i64>) -> Result<(), CoreError> {
    db.set_head(unit_id, snapshot_id)?;
    db.journal_set(journal_id, "done", pre_snapshot, "restored and verified")?;
    if let Err(e) = cleanup_staging(db, store, staging, pre_snapshot) {
        db.log_event("restore_cleanup", Some(unit_id), &e)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn rollback(
    db: &StateDb,
    store: &Store,
    journal_id: i64,
    target: &Path,
    old_entry: &Path,
    had_old: bool,
    staging: &Path,
    pre: Option<i64>,
    why: String,
) -> CoreError {
    if had_old && fs::symlink_metadata(target).is_err() && fs::rename(old_entry, target).is_err() {
        let _ = db.journal_set(journal_id, "needs_attention", pre, &format!("{why}; rollback failed, previous data is in {}", old_entry.display()));
        return CoreError::Refused(format!("{why}; ROLLBACK FAILED — previous data kept at {} and in the store", old_entry.display()));
    }
    let _ = db.journal_set(journal_id, "rolled_back", pre, &why);
    let _ = cleanup_staging(db, store, staging, pre);
    CoreError::Refused(format!("{why}; rolled back, local data unchanged"))
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoveryAction {
    pub journal_id: i64,
    pub action: String,
}

/// Completes or rolls back restores that were interrupted. Must run before any new restore and
/// whenever the tool starts with the emulator not running.
pub fn recover(db: &mut StateDb, store: &Store, env: &dyn RestoreEnv) -> Result<Vec<RecoveryAction>, CoreError> {
    let open = db.journal_open()?;
    if open.is_empty() {
        return Ok(vec![]);
    }
    gate(env)?;
    let mut actions = Vec::new();
    for j in open {
        let action = recover_one(db, store, &j)?;
        actions.push(RecoveryAction { journal_id: j.id, action });
    }
    Ok(actions)
}

fn recover_one(db: &StateDb, store: &Store, j: &JournalRow) -> Result<String, CoreError> {
    let staging = PathBuf::from(&j.staging);
    let target = PathBuf::from(&j.target);
    if j.state == "needs_attention" {
        return Ok(format!("still needs attention: {}", j.detail));
    }
    if j.state == "staging" || j.staging.is_empty() {
        // Nothing was moved yet; the staging folder only holds copies of stored data.
        let _ = fs::remove_dir_all(&staging);
        db.journal_set(j.id, "aborted", None, "interrupted before swap; discarded staging")?;
        return Ok("aborted (interrupted before swap)".into());
    }
    let top = target.file_name().map(PathBuf::from).unwrap_or_default();
    let root = target.parent().map(Path::to_path_buf).unwrap_or_default();
    let new_entry = staging.join("new").join(&top);
    let old_entry = staging.join("old").join(&top);
    let m = db.manifest(j.snapshot_id)?;
    let exists = |p: &Path| fs::symlink_metadata(p).is_ok();
    let (t, n, o) = (exists(&target), exists(&new_entry), exists(&old_entry));
    match (t, n, o) {
        (true, false, _) => {
            // Swap completed before the crash.
            match verify_at(&root, &m) {
                Ok(()) => {
                    finish(db, store, j.id, j.unit_id, j.snapshot_id, &staging, j.pre_snapshot)?;
                    Ok("completed (swap had finished)".into())
                }
                Err(e) => {
                    db.journal_set(
                        j.id,
                        "needs_attention",
                        None,
                        &format!("target does not match the version: {e}; previous data in {}", old_entry.display()),
                    )?;
                    Ok("needs attention (target mismatch)".into())
                }
            }
        }
        (false, true, _) => {
            // Old moved aside, new not yet in: roll forward with the verified staged copy.
            if verify_at(&staging.join("new"), &m).is_ok() && fs::rename(&new_entry, &target).is_ok() && verify_at(&root, &m).is_ok() {
                finish(db, store, j.id, j.unit_id, j.snapshot_id, &staging, j.pre_snapshot)?;
                Ok("completed (rolled forward)".into())
            } else if o && fs::rename(&old_entry, &target).is_ok() {
                db.journal_set(j.id, "rolled_back", None, "roll-forward impossible; previous data restored")?;
                let _ = cleanup_staging(db, store, &staging, j.pre_snapshot);
                Ok("rolled back".into())
            } else {
                db.journal_set(j.id, "needs_attention", None, "neither roll-forward nor rollback possible")?;
                Ok("needs attention".into())
            }
        }
        (true, true, false) => {
            // Crashed before the current data was moved aside: nothing changed.
            let _ = fs::remove_dir_all(&staging);
            db.journal_set(j.id, "aborted", None, "interrupted before the first rename")?;
            Ok("aborted (nothing had changed)".into())
        }
        (false, false, true) => {
            if fs::rename(&old_entry, &target).is_ok() {
                db.journal_set(j.id, "rolled_back", None, "new data missing; previous data restored")?;
                Ok("rolled back".into())
            } else {
                db.journal_set(j.id, "needs_attention", None, "could not move previous data back")?;
                Ok("needs attention".into())
            }
        }
        _ => {
            db.journal_set(j.id, "needs_attention", None, &format!("unexpected state (target={t}, new={n}, old={o})"))?;
            Ok("needs attention (unexpected state)".into())
        }
    }
}

/// Writes a stored version to a new location that must not exist yet ("keep both": export as a
/// separate card or folder). Never overwrites anything.
pub fn export(db: &StateDb, store: &Store, snapshot_id: i64, dest: &Path) -> Result<PathBuf, CoreError> {
    let m = db.manifest(snapshot_id)?;
    let top = top_entry(&m)?;
    if fs::symlink_metadata(dest).is_ok() {
        return Err(CoreError::Refused(format!("{} already exists; choose a new name", dest.display())));
    }
    let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let staging = parent.join(format!(".rgs-export-{}-{snapshot_id}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let r = (|| -> Result<(), CoreError> {
        for f in &m.files {
            let data = store.read_verified(&f.sha256)?;
            let p = staging.join(native(&f.rel_path));
            fs::create_dir_all(p.parent().expect("has parent"))?;
            let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&p)?;
            out.write_all(&data)?;
            out.sync_all()?;
        }
        verify_at(&staging, &m).map_err(CoreError::Refused)?;
        if fs::symlink_metadata(dest).is_ok() {
            return Err(CoreError::Refused(format!("{} appeared meanwhile", dest.display())));
        }
        fs::rename(staging.join(native(&top)), dest)?;
        Ok(())
    })();
    let _ = fs::remove_dir_all(&staging);
    r.map(|_| dest.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conflict::{decide, SyncDecision};
    use crate::snapshot::{assess, UnitStatus};
    use crate::store::tests::TempDir;
    use std::cell::Cell;

    #[derive(Default)]
    struct FakeEnv {
        calls: Cell<usize>,
        /// Gate call number (1-based) from which the emulator appears to be running.
        running_from_call: Option<usize>,
        reject: bool,
    }
    impl RestoreEnv for FakeEnv {
        fn quiescent(&self) -> Result<(), String> {
            let n = self.calls.get() + 1;
            self.calls.set(n);
            match self.running_from_call {
                Some(k) if n >= k => Err("fake emulator started".into()),
                _ => Ok(()),
            }
        }
        fn validate(&self, staged: &SaveUnit) -> Vec<Finding> {
            if self.reject {
                vec![Finding::new(Severity::Error, "test.reject", "rejected").at(&staged.root)]
            } else {
                vec![]
            }
        }
    }

    struct Fx {
        t: TempDir,
        db: StateDb,
        store: Store,
        pid: i64,
    }

    impl Fx {
        fn new(tag: &str) -> Self {
            let t = TempDir::new(tag);
            let db = StateDb::open(&t.0.join("state.db")).unwrap();
            let store = Store::open(t.0.join("store")).unwrap();
            let pid = db.profile_id("test", "root").unwrap();
            fs::create_dir_all(t.0.join("memcards").join("Card.ps2")).unwrap();
            Fx { t, db, store, pid }
        }
        fn card(&self) -> PathBuf {
            self.t.0.join("memcards").join("Card.ps2")
        }
        fn staging(&self) -> PathBuf {
            self.t.0.join("memcards").join(".rgs-staging")
        }
        /// Writes a folder save dir and returns its unit as discovery would.
        fn write_save(&self, files: &[(&str, &[u8])]) -> SaveUnit {
            let dir = self.card().join("SAVE");
            let _ = fs::remove_dir_all(&dir);
            for (p, d) in files {
                let f = dir.join(p);
                fs::create_dir_all(f.parent().unwrap()).unwrap();
                fs::write(f, d).unwrap();
            }
            self.discover().unwrap()
        }
        fn discover(&self) -> Option<SaveUnit> {
            let dir = self.card().join("SAVE");
            if !dir.exists() {
                return None;
            }
            let mut files = Vec::new();
            fn walk(base: &Path, d: &Path, out: &mut Vec<UnitFile>) {
                let mut es: Vec<_> = fs::read_dir(d).unwrap().flatten().collect();
                es.sort_by_key(|e| e.file_name());
                for e in es {
                    let p = e.path();
                    if p.is_dir() {
                        walk(base, &p, out);
                    } else {
                        let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                        out.push(UnitFile { rel_path: rel, size: fs::metadata(&p).unwrap().len() });
                    }
                }
            }
            walk(&self.card(), &dir, &mut files);
            Some(SaveUnit {
                adapter: "test".into(),
                card_id: "Card.ps2".into(),
                unit_key: "SAVE".into(),
                kind: UnitKind::FolderSaveDir,
                root: self.card(),
                files,
                game_hint: None,
            })
        }
        fn snap(&mut self, u: &SaveUnit) -> i64 {
            match snapshot_unit(&mut self.db, &self.store, self.pid, u, "test").unwrap() {
                SnapshotOutcome::Created { snapshot_id, .. } | SnapshotOutcome::AlreadyCurrent { snapshot_id } => snapshot_id,
            }
        }
        fn restore(&mut self, snapshot_id: i64, env: &FakeEnv, fault: Option<FaultPoint>) -> Result<RestoreOutcome, CoreError> {
            let cur = self.discover();
            let card = self.card();
            let staging = self.staging();
            let req = RestoreRequest {
                profile_id: self.pid,
                snapshot_id,
                current: cur.as_ref(),
                root: &card,
                kind: UnitKind::FolderSaveDir,
                adapter: "test",
                staging_base: &staging,
            };
            restore(&mut self.db, &self.store, env, &req, fault)
        }
        fn content(&self) -> Option<Vec<(String, Vec<u8>)>> {
            self.discover().map(|u| u.files.iter().map(|f| (f.rel_path.clone(), fs::read(self.card().join(native(&f.rel_path))).unwrap())).collect())
        }
    }

    fn v1() -> Vec<(&'static str, &'static [u8])> {
        vec![("data", b"version one"), ("_pcsx2_index", b"{v1}"), ("_pcsx2_meta/icon.sys", b"m")]
    }
    fn v2() -> Vec<(&'static str, &'static [u8])> {
        vec![("data", b"version two, longer"), ("_pcsx2_index", b"{v2}")]
    }
    fn expect(files: &[(&str, &[u8])]) -> Option<Vec<(String, Vec<u8>)>> {
        let mut v: Vec<(String, Vec<u8>)> = files.iter().map(|(p, d)| (format!("SAVE/{p}"), d.to_vec())).collect();
        v.sort();
        Some(v)
    }
    fn sorted(c: Option<Vec<(String, Vec<u8>)>>) -> Option<Vec<(String, Vec<u8>)>> {
        c.map(|mut v| {
            v.sort();
            v
        })
    }

    #[test]
    fn restore_replaces_whole_dir_with_pre_backup() {
        let mut fx = Fx::new("restore-ok");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        fx.write_save(&v2()); // the player saved again, not yet snapshotted
        let out = fx.restore(s1, &FakeEnv::default(), None).unwrap();
        let RestoreOutcome::Restored { pre_snapshot: Some(pre), .. } = out else { panic!("{out:?}") };
        assert_eq!(sorted(fx.content()), expect(&v1()), "v1 restored, v2's extra/removed files handled");
        // The overwritten v2 is a restorable version.
        let m = fx.db.manifest(pre).unwrap();
        let data = m.files.iter().find(|f| f.rel_path == "SAVE/data").unwrap();
        assert_eq!(fx.store.read_verified(&data.sha256).unwrap(), b"version two, longer");
        // Status is clean, staging removed.
        let u = fx.discover().unwrap();
        assert_eq!(assess(&fx.db, fx.pid, &u).unwrap().status, UnitStatus::Unchanged);
        assert!(fs::read_dir(fx.staging()).unwrap().next().is_none());
    }

    #[test]
    fn restore_same_content_is_noop() {
        let mut fx = Fx::new("restore-noop");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        assert!(matches!(fx.restore(s1, &FakeEnv::default(), None).unwrap(), RestoreOutcome::AlreadyCurrent { .. }));
    }

    #[test]
    fn restore_into_missing_unit() {
        let mut fx = Fx::new("restore-missing");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        fs::remove_dir_all(fx.card().join("SAVE")).unwrap();
        assert!(matches!(fx.restore(s1, &FakeEnv::default(), None).unwrap(), RestoreOutcome::Restored { pre_snapshot: None, .. }));
        assert_eq!(sorted(fx.content()), expect(&v1()));
    }

    #[test]
    fn unknown_data_at_target_is_never_replaced() {
        let mut fx = Fx::new("restore-unknown");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        fx.write_save(&v2());
        let card = fx.card();
        let staging = fx.staging();
        let req = RestoreRequest {
            profile_id: fx.pid,
            snapshot_id: s1,
            current: None,
            root: &card,
            kind: UnitKind::FolderSaveDir,
            adapter: "test",
            staging_base: &staging,
        };
        assert!(matches!(restore(&mut fx.db, &fx.store, &FakeEnv::default(), &req, None), Err(CoreError::Refused(_))));
        assert_eq!(sorted(fx.content()), expect(&v2()));
    }

    #[test]
    fn failing_pre_backup_leaves_local_data_unchanged() {
        // Invariant: never overwrite without a restorable backup (plan §4.4 fault injection).
        let mut fx = Fx::new("restore-nobackup");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        fx.write_save(&v2());
        // Break the store's staging area so no new blob can be written.
        let tmp = fx.t.0.join("store").join("tmp");
        fs::remove_dir_all(&tmp).unwrap();
        fs::write(&tmp, b"not a directory").unwrap();
        assert!(matches!(fx.restore(s1, &FakeEnv::default(), None), Err(CoreError::Refused(_))));
        assert_eq!(sorted(fx.content()), expect(&v2()));
    }

    #[test]
    fn emulator_starting_mid_restore_rolls_back() {
        let mut fx = Fx::new("restore-gate");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        fx.write_save(&v2());
        // Gate calls: 1 = start, 2 = before first rename, 3 = before second rename.
        for k in [1, 2, 3] {
            let env = FakeEnv { running_from_call: Some(k), ..Default::default() };
            let r = fx.restore(s1, &env, None);
            assert!(matches!(r, Err(CoreError::Refused(_))), "k={k}: {r:?}");
            assert_eq!(sorted(fx.content()), expect(&v2()), "k={k}: local data must be unchanged");
        }
        assert!(fx.db.journal_open().unwrap().is_empty());
    }

    #[test]
    fn validation_failure_blocks_activation() {
        let mut fx = Fx::new("restore-invalid");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        fx.write_save(&v2());
        let env = FakeEnv { reject: true, ..Default::default() };
        assert!(fx.restore(s1, &env, None).is_err());
        assert_eq!(sorted(fx.content()), expect(&v2()));
    }

    #[test]
    fn corrupt_blob_blocks_restore() {
        let mut fx = Fx::new("restore-corrupt");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        fx.write_save(&v2());
        let m = fx.db.manifest(s1).unwrap();
        let obj = fx.store.object_path(&m.files[0].sha256);
        let mut p = fs::metadata(&obj).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        fs::set_permissions(&obj, p).unwrap();
        fs::write(&obj, b"garbage").unwrap();
        assert!(matches!(fx.restore(s1, &FakeEnv::default(), None), Err(CoreError::Refused(_))));
        assert_eq!(sorted(fx.content()), expect(&v2()));
    }

    #[test]
    fn crash_at_every_step_recovers_to_old_or_new_never_mixed() {
        for point in [FaultPoint::AfterStaging, FaultPoint::AfterPreBackup, FaultPoint::AfterMoveOld, FaultPoint::AfterMoveNew] {
            let mut fx = Fx::new(&format!("crash-{point:?}"));
            let u1 = fx.write_save(&v1());
            let s1 = fx.snap(&u1);
            fx.write_save(&v2());
            assert!(fx.restore(s1, &FakeEnv::default(), Some(point)).is_err());
            // "Restart": reopen the database and recover.
            let db_path = fx.t.0.join("state.db");
            fx.db = StateDb::open(&db_path).unwrap();
            let actions = recover(&mut fx.db, &fx.store, &FakeEnv::default()).unwrap();
            assert_eq!(actions.len(), 1, "{point:?}");
            let c = sorted(fx.content());
            match point {
                FaultPoint::AfterStaging | FaultPoint::AfterPreBackup => assert_eq!(c, expect(&v2()), "{point:?}: nothing had changed"),
                FaultPoint::AfterMoveOld | FaultPoint::AfterMoveNew => assert_eq!(c, expect(&v1()), "{point:?}: completed"),
            }
            assert!(fx.db.journal_open().unwrap().is_empty(), "{point:?}: journal closed");
            // v2 is always recoverable: either on disk or as a stored version.
            let uid = fx.db.find_unit(fx.pid, "Card.ps2", "SAVE").unwrap().unwrap();
            let v2_hash = UnitManifest::from_entries(
                v2().iter()
                    .map(|(p, d)| crate::manifest::FileEntry {
                        rel_path: format!("SAVE/{p}"),
                        size: d.len() as u64,
                        sha256: crate::hash::Sha256Hex::of_bytes(d),
                    })
                    .collect(),
            )
            .unit_hash;
            let on_disk = c == expect(&v2());
            let stored = fx.db.snapshots(uid).unwrap().iter().any(|s| s.unit_hash == v2_hash);
            assert!(on_disk || stored, "{point:?}: v2 lost");
        }
    }

    #[test]
    fn export_never_overwrites() {
        let mut fx = Fx::new("export");
        let u1 = fx.write_save(&v1());
        let s1 = fx.snap(&u1);
        let dest = fx.t.0.join("exports").join("SAVE-conflict");
        export(&fx.db, &fx.store, s1, &dest).unwrap();
        assert_eq!(fs::read(dest.join("data")).unwrap(), b"version one");
        assert!(matches!(export(&fx.db, &fx.store, s1, &dest), Err(CoreError::Refused(_))));
    }

    #[test]
    fn two_devices_conflict_is_detected_and_both_kept() {
        // Device A and B start from the same synced version (base), then both play offline.
        let mut a = Fx::new("dev-a");
        let mut b = Fx::new("dev-b");
        let base_a = a.snap(&a.write_save(&v1()));
        let base_b = b.snap(&b.write_save(&v1()));
        let ua = a.db.find_unit(a.pid, "Card.ps2", "SAVE").unwrap().unwrap();
        let ub = b.db.find_unit(b.pid, "Card.ps2", "SAVE").unwrap().unwrap();
        a.db.set_base(ua, Some(base_a)).unwrap();
        b.db.set_base(ub, Some(base_b)).unwrap();
        let base_hash = a.db.base(ua).unwrap().unwrap().unit_hash;
        assert_eq!(base_hash, b.db.base(ub).unwrap().unwrap().unit_hash);

        let sa = a.snap(&a.write_save(&v2()));
        let sb = b.snap(&b.write_save(&[("data", b"device B progress")]));
        let ha = a.db.snapshot(sa).unwrap().unwrap().unit_hash;
        let hb = b.db.snapshot(sb).unwrap().unwrap().unit_hash;
        // A uploads first (remote = base) -> push; then B sees A's version as remote -> conflict.
        assert_eq!(decide(Some(&base_hash), Some(&ha), Some(&base_hash)), SyncDecision::PushLocal);
        assert_eq!(decide(Some(&base_hash), Some(&hb), Some(&ha)), SyncDecision::Conflict);
        // Keep both: B exports A's version next to its own data; B's save is untouched.
        // (Simulated transfer: A's blobs are imported into B's store via A's exported files.)
        let transfer = a.t.0.join("transfer").join("SAVE");
        export(&a.db, &a.store, sa, &transfer).unwrap();
        let conflict_copy = b.t.0.join("exports").join("SAVE (conflict from device A)");
        fs::create_dir_all(conflict_copy.parent().unwrap()).unwrap();
        fs::rename(&transfer, &conflict_copy).unwrap();
        assert_eq!(sorted(b.content()), expect(&[("data", b"device B progress")]));
        assert_eq!(fs::read(conflict_copy.join("data")).unwrap(), b"version two, longer");
    }
}
