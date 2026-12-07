// SPDX-License-Identifier: AGPL-3.0-or-later
//! Application services shared by `rgs` (CLI) and the desktop GUI.
//!
//! This is the **only** place where front ends change data (ADR-0004 "one write path"): every
//! write goes through the session lock, the PCSX2 quiescence gate, crash recovery, and the core
//! snapshot/restore engines. Front ends only format and present the results.

pub mod launch;
pub mod overview;
pub mod setup;

use rgs_adapter_api::{SaveUnit, Severity, UnitKind};
use rgs_core::db::{SnapshotRow, StateDb};
use rgs_core::restore::{recover, restore, RecoveryAction, RestoreEnv, RestoreOutcome, RestoreRequest};
use rgs_core::session::{check_quiescent, ProcessProbe, SessionLock};
use rgs_core::snapshot::{snapshot_unit, SnapshotOutcome};
use rgs_core::store::Store;
use rgs_core::{Sha256Hex, UnitManifest};
use rgs_pcsx2::config::LocateOptions;
use rgs_pcsx2::discover::ScanReport;
use rgs_pcsx2::Pcsx2Adapter;
use serde::Serialize;
use std::path::PathBuf;

pub use rgs_pcsx2;

/// RetroGameSync's own data: snapshot store and state database.
pub struct State {
    pub db: StateDb,
    pub store: Store,
    pub dir: PathBuf,
}

/// Default state folder: `<local app data>/RetroGameSync`.
pub fn default_state_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("RetroGameSync"))
}

pub fn open_state(dir: Option<PathBuf>) -> Result<State, String> {
    let dir = match dir {
        Some(d) => d,
        None => default_state_dir().ok_or("cannot determine the local app data folder; use --state")?,
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let store = Store::open(dir.join("store")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let db = StateDb::open(&dir.join("state.db")).map_err(|e| format!("state database: {e}"))?;
    Ok(State { db, store, dir })
}

pub fn locate(opts: &LocateOptions) -> Result<Pcsx2Adapter, String> {
    Pcsx2Adapter::locate(opts).map_err(|e| e.to_string())
}

/// Profile key: the absolute data root path (not canonicalized, so it matches what the user passed).
pub fn profile_id(st: &State, adapter: &Pcsx2Adapter) -> Result<i64, String> {
    let abs = std::path::absolute(&adapter.paths.data_root).unwrap_or_else(|_| adapter.paths.data_root.clone());
    st.db.profile_id("pcsx2", &abs.to_string_lossy()).map_err(|e| e.to_string())
}

/// Real PCSX2 process probe (name-based, see `rgs_pcsx2::process`).
pub struct Probe;

impl ProcessProbe for Probe {
    fn running(&self) -> std::io::Result<Vec<String>> {
        rgs_pcsx2::process::running_pcsx2()
    }
}

/// PCSX2 services for the restore engine.
pub struct Pcsx2Env;

impl RestoreEnv for Pcsx2Env {
    fn quiescent(&self) -> Result<(), String> {
        check_quiescent(&Probe)
    }
    fn validate(&self, staged: &SaveUnit) -> Vec<rgs_adapter_api::Finding> {
        rgs_pcsx2::validate::validate_staged(staged)
    }
}

/// Takes the session lock and checks that PCSX2 is not running.
pub fn lock_and_gate(st: &State, pid: i64, purpose: &str) -> Result<SessionLock, String> {
    let lock = SessionLock::try_acquire(&st.dir, pid, purpose).map_err(|e| e.to_string())?;
    check_quiescent(&Probe).map_err(|e| format!("{e}; close PCSX2 first (memory cards may be mid-write)"))?;
    Ok(lock)
}

pub fn run_recovery(st: &mut State) -> Result<Vec<RecoveryAction>, String> {
    recover(&mut st.db, &st.store, &Pcsx2Env).map_err(|e| format!("recovery of interrupted restores failed: {e}"))
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapLine {
    pub card_id: String,
    pub unit_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<SnapshotOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Snapshots every discovered unit. Caller must hold the session lock and have checked the gate.
pub fn snapshot_all(st: &mut State, pid: i64, report: &ScanReport, reason: &str) -> Vec<SnapLine> {
    report
        .discovery
        .units
        .iter()
        .map(|u| match snapshot_unit(&mut st.db, &st.store, pid, u, reason) {
            Ok(o) => SnapLine { card_id: u.card_id.clone(), unit_key: u.unit_key.clone(), outcome: Some(o), error: None },
            Err(e) => SnapLine { card_id: u.card_id.clone(), unit_key: u.unit_key.clone(), outcome: None, error: Some(e.to_string()) },
        })
        .collect()
}

/// Locks, gates and snapshots everything ("back up now").
pub fn backup_now(st: &mut State, adapter: &Pcsx2Adapter, reason: &str) -> Result<(Vec<SnapLine>, ScanReport), String> {
    let pid = profile_id(st, adapter)?;
    let _lock = lock_and_gate(st, pid, reason)?;
    let report = adapter.scan();
    let lines = snapshot_all(st, pid, &report, reason);
    Ok((lines, report))
}

/// Raw images only: is the change limited to PCSX2's checksum at 0x210? (diagnostic)
pub fn checksum_only_change(st: &State, unit: &SaveUnit, head_id: i64) -> bool {
    if unit.kind != UnitKind::RawImage || unit.files.len() != 1 {
        return false;
    }
    let Ok(m) = st.db.manifest(head_id) else { return false };
    let Some(old) = m.files.first() else { return false };
    let Ok(old) = st.store.read_verified(&old.sha256) else { return false };
    let Ok(new) = std::fs::read(unit.root.join(&unit.files[0].rel_path)) else { return false };
    rgs_pcsx2::format::differs_only_in_checksum(&old, &new)
}

pub fn unit_label(card_id: &str, unit_key: &str) -> String {
    if card_id == unit_key {
        card_id.to_string()
    } else {
        format!("{card_id} :: {unit_key}")
    }
}

/// Why a restore cannot run now. `code` is stable (front ends translate it); `message` is English.
#[derive(Debug, Clone, Serialize)]
pub struct Blocker {
    /// `blocking_finding`, `crash_leftover`, `folder_card_missing` or `pcsx2_running`.
    pub code: &'static str,
    pub message: String,
}

impl Blocker {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

/// What a restore would do; produced without changing anything.
#[derive(Debug, Clone, Serialize)]
pub struct RestorePlan {
    pub snapshot: SnapshotRow,
    pub card_id: String,
    pub unit_key: String,
    pub label: String,
    pub kind: UnitKind,
    /// Whether the unit currently exists on disk (and will be backed up before being replaced).
    pub current_exists: bool,
    /// Reasons the restore cannot run now; empty if it can.
    pub blockers: Vec<Blocker>,
}

/// Checks a restore request and describes it. Read-only.
pub fn plan_restore(st: &State, adapter: &Pcsx2Adapter, snapshot_id: i64) -> Result<(RestorePlan, ScanReport), String> {
    let pid = profile_id(st, adapter)?;
    let (unit_id, card_id, unit_key) = st.db.snapshot_unit_info(snapshot_id).map_err(|e| e.to_string())?.ok_or(format!("version #{snapshot_id} not found"))?;
    let units = st.db.units(pid).map_err(|e| e.to_string())?;
    let unit = units.iter().find(|u| u.id == unit_id).ok_or(format!("version #{snapshot_id} belongs to a different PCSX2 data folder"))?;
    let kind: UnitKind = serde_json::from_value(serde_json::Value::String(unit.kind.clone())).map_err(|_| format!("unknown unit kind '{}'", unit.kind))?;
    let snapshot = st.db.snapshot(snapshot_id).map_err(|e| e.to_string())?.ok_or("version vanished")?;
    let report = adapter.scan();
    let current_exists = report.discovery.units.iter().any(|u| u.card_id == card_id && u.unit_key == unit_key);
    let mut blockers: Vec<Blocker> =
        report.discovery.findings.iter().filter(|f| f.severity == Severity::Error).map(|f| Blocker::new("blocking_finding", f.message.clone())).collect();
    if kind == UnitKind::CrashLeftover {
        blockers.push(Blocker::new("crash_leftover", "crash leftovers are never restored in place; use `rgs orphan` or export"));
    }
    if kind == UnitKind::FolderSaveDir && !adapter.paths.memcards_dir.join(&card_id).join("_pcsx2_superblock").is_file() {
        blockers.push(Blocker::new("folder_card_missing", format!("folder card '{card_id}' does not exist here; export the version instead")));
    }
    if let Err(e) = check_quiescent(&Probe) {
        blockers.push(Blocker::new("pcsx2_running", format!("{e}; close PCSX2 first")));
    }
    let label = unit_label(&card_id, &unit_key);
    Ok((RestorePlan { snapshot, card_id, unit_key, label, kind, current_exists, blockers }, report))
}

/// Restores a stored version through the core engine (lock, gate, recovery, pre-backup, staging,
/// verification, journaled swap).
pub fn execute_restore(st: &mut State, adapter: &Pcsx2Adapter, snapshot_id: i64) -> Result<(RestoreOutcome, Vec<RecoveryAction>), String> {
    match restore_guarded(st, adapter, snapshot_id, None)? {
        GuardedRestore::Done { outcome, recovered } => Ok((outcome, recovered)),
        GuardedRestore::LocalChanged { detail } => Err(detail),
    }
}

/// Result of [`execute_restore_if_unchanged`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "result")]
pub enum GuardedRestore {
    Done {
        outcome: RestoreOutcome,
        recovered: Vec<RecoveryAction>,
    },
    /// The unit on disk is no longer what the caller decided on; nothing was changed.
    LocalChanged {
        detail: String,
    },
}

/// Like [`execute_restore`], but only while the unit on disk still has exactly the content
/// `expected` (`None`: the unit must not exist). Checked under the session lock with PCSX2 closed,
/// right before the restore, so a save made after the caller's decision is never replaced
/// (server sync: such a change becomes a conflict instead).
pub fn execute_restore_if_unchanged(st: &mut State, adapter: &Pcsx2Adapter, snapshot_id: i64, expected: Option<&Sha256Hex>) -> Result<GuardedRestore, String> {
    restore_guarded(st, adapter, snapshot_id, Some(expected))
}

fn restore_guarded(st: &mut State, adapter: &Pcsx2Adapter, snapshot_id: i64, guard: Option<Option<&Sha256Hex>>) -> Result<GuardedRestore, String> {
    let pid = profile_id(st, adapter)?;
    let _lock = lock_and_gate(st, pid, "restore")?;
    let recovered = run_recovery(st)?;
    let (plan, report) = plan_restore(st, adapter, snapshot_id)?;
    if !plan.blockers.is_empty() {
        return Err(plan.blockers.iter().map(|b| b.message.as_str()).collect::<Vec<_>>().join("; "));
    }
    let current = report.discovery.units.iter().find(|u| u.card_id == plan.card_id && u.unit_key == plan.unit_key);
    if let Some(expected) = guard {
        let on_disk = match current {
            None => None,
            Some(u) => Some(UnitManifest::compute(u).map_err(|e| format!("{}: {e}", plan.label))?.unit_hash),
        };
        if on_disk.as_ref() != expected {
            return Ok(GuardedRestore::LocalChanged { detail: format!("{} changed on this computer since the decision; not replaced", plan.label) });
        }
    }
    let mc = &adapter.paths.memcards_dir;
    let root = match plan.kind {
        UnitKind::FolderSaveDir | UnitKind::FolderCardMeta => mc.join(&plan.card_id),
        UnitKind::RawImage | UnitKind::NoEccImage | UnitKind::CrashLeftover => mc.clone(),
    };
    let staging = rgs_pcsx2::validate::staging_dir(mc);
    let req = RestoreRequest { profile_id: pid, snapshot_id, current, root: &root, kind: plan.kind, adapter: "pcsx2", staging_base: &staging };
    let out = restore(&mut st.db, &st.store, &Pcsx2Env, &req, None).map_err(|e| e.to_string());
    // Remove the empty staging base again so the memcards folder stays as PCSX2 left it.
    let _ = std::fs::remove_dir(&staging);
    Ok(GuardedRestore::Done { outcome: out?, recovered })
}
