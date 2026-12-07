// SPDX-License-Identifier: AGPL-3.0-or-later
//! Download of newer server versions (ADR-0006, step "pull").
//!
//! Three phases, so that bringing data onto the device always goes through the normal restore
//! engine of the front end (`rgs_app::execute_restore_if_unchanged`):
//!
//! 1. [`plan_pull`]: three-way decision per unit; only `PullRemote` (the server changed, this
//!    device did not) is planned. Conflicts, deletions and crash leftovers are never pulled.
//! 2. [`fetch`]: download the manifest and every missing blob, verify each blob's SHA-256 and the
//!    unit hash, store them in the local store and record the version as a local snapshot
//!    **without** making it the head. Nothing on disk outside the store changes.
//! 3. The caller restores that snapshot (lock, PCSX2 gate, check that the unit on disk is still
//!    `expected_local`, pre-backup, staging, verified journaled swap), then calls
//!    [`record_applied`], which makes the version the agreed base.
//!
//! An interruption in phase 2 leaves only verified blobs (and perhaps an unused snapshot row); an
//! interruption in phase 3 is handled by the restore journal. Either way the save on disk is the
//! old or the new version.

use crate::http::check;
use crate::http::Body;
use crate::{RemoteError, Session};
use rgs_core::conflict::{decide, SyncDecision};
use rgs_core::db::StateDb;
use rgs_core::store::{ObjectState, Store};
use rgs_core::{FileEntry, Sha256Hex, UnitManifest};
use rgs_protocol::api::{UnitSummary, VersionDetail};
use serde::Serialize;

/// Units of this kind are recovery copies; they are never restored in place.
const CRASH_LEFTOVER: &str = "crash_leftover";

/// A server version this device should take over.
#[derive(Debug, Clone, Serialize)]
pub struct PullItem {
    pub card_id: String,
    pub unit_key: String,
    pub kind: String,
    pub game_hint: Option<String>,
    pub server_unit_id: i64,
    pub version_id: i64,
    pub unit_hash: Sha256Hex,
    pub size: u64,
    /// Content the unit on disk must still have when the version is applied (`None`: the unit
    /// must not exist here).
    pub expected_local: Option<Sha256Hex>,
}

/// A server unit that is deliberately not pulled.
#[derive(Debug, Clone, Serialize)]
pub struct PullSkip {
    pub card_id: String,
    pub unit_key: String,
    /// `conflict`, `crash_leftover`, `remote_deleted` or `local_deleted`.
    pub reason: &'static str,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PullPlan {
    pub items: Vec<PullItem>,
    pub skipped: Vec<PullSkip>,
}

/// A version downloaded, verified and recorded locally, ready to be restored.
#[derive(Debug, Clone, Serialize)]
pub struct Fetched {
    pub item: PullItem,
    pub unit_id: i64,
    pub snapshot_id: i64,
    pub blobs_downloaded: usize,
}

fn hash(s: &rgs_protocol::Sha256Hex) -> Result<Sha256Hex, RemoteError> {
    Sha256Hex::parse(s.as_str()).ok_or_else(|| RemoteError::Protocol(format!("invalid hash '{s}'")))
}

/// Decides per server unit of `adapter` whether this device should take the server's head.
pub fn plan_pull(db: &StateDb, session: &mut Session, profile_id: i64, adapter: &str) -> Result<PullPlan, RemoteError> {
    let remote: Vec<UnitSummary> = session.get("/units")?;
    let mut plan = PullPlan::default();
    for u in remote.into_iter().filter(|u| u.unit.adapter == adapter) {
        let (card_id, unit_key) = (u.unit.card_id.clone(), u.unit.unit_key.clone());
        let skip = |reason| PullSkip { card_id: card_id.clone(), unit_key: unit_key.clone(), reason };
        let local_id = db.find_unit(profile_id, &card_id, &unit_key)?;
        let (local, base) = match local_id {
            Some(id) => (db.head(id)?.map(|s| s.unit_hash), db.base(id)?.map(|s| s.unit_hash)),
            None => (None, None),
        };
        let remote_head = u.head.as_ref();
        let remote_hash = remote_head.map(|h| hash(&h.unit_hash)).transpose()?;
        match decide(base.as_ref(), local.as_ref(), remote_hash.as_ref()) {
            SyncDecision::PullRemote => {}
            SyncDecision::Conflict => {
                plan.skipped.push(skip("conflict"));
                continue;
            }
            SyncDecision::RemoteDeleted => {
                plan.skipped.push(skip("remote_deleted"));
                continue;
            }
            SyncDecision::LocalDeleted => {
                plan.skipped.push(skip("local_deleted"));
                continue;
            }
            SyncDecision::InSync | SyncDecision::PushLocal => continue,
        }
        if u.kind == CRASH_LEFTOVER {
            plan.skipped.push(skip("crash_leftover"));
            continue;
        }
        let (Some(h), Some(unit_hash)) = (remote_head, remote_hash) else { continue };
        plan.items.push(PullItem {
            card_id,
            unit_key,
            kind: u.kind.clone(),
            game_hint: u.game_hint.clone(),
            server_unit_id: u.id,
            version_id: h.id,
            unit_hash,
            size: h.size,
            expected_local: local,
        });
    }
    Ok(plan)
}

/// Downloads and verifies one planned version and records it as a local (non-head) snapshot.
/// `new_unit_root` is stored as the root of a unit this device has never seen (discovery replaces
/// it once the unit exists on disk).
pub fn fetch(db: &mut StateDb, store: &Store, session: &mut Session, profile_id: i64, item: &PullItem, new_unit_root: &str) -> Result<Fetched, RemoteError> {
    let detail: VersionDetail = session.get(&format!("/units/{}/versions/{}", item.server_unit_id, item.version_id))?;
    let wire = detail.manifest.validated().map_err(|e| RemoteError::Protocol(format!("server manifest: {e}")))?;
    if wire.unit_hash.as_str() != item.unit_hash.as_str() || detail.version.id != item.version_id {
        return Err(RemoteError::Protocol("server version does not match the planned one".into()));
    }
    let files = wire
        .files
        .iter()
        .map(|f| Ok(FileEntry { rel_path: f.rel_path.clone(), size: f.size, sha256: hash(&f.sha256)? }))
        .collect::<Result<Vec<_>, RemoteError>>()?;
    let manifest = UnitManifest::from_entries(files);
    if manifest.unit_hash != item.unit_hash {
        return Err(RemoteError::Protocol("unit hash of the downloaded manifest does not match".into()));
    }
    let mut downloaded = 0;
    for f in &manifest.files {
        if store.check(&f.sha256)? == ObjectState::Ok {
            continue;
        }
        let (status, bytes) = session.send_raw("GET", &format!("/blobs/{}", f.sha256), || Ok(Body::Empty))?;
        let bytes = check(status, bytes)?;
        if bytes.len() as u64 != f.size {
            return Err(RemoteError::Protocol(format!("'{}': received {} bytes, expected {}", f.rel_path, bytes.len(), f.size)));
        }
        // Hash-checked before it gets its content address; wrong bytes are never stored.
        store.put_bytes(&bytes, &f.sha256)?;
        downloaded += 1;
    }
    let unit_id = db.ensure_unit(profile_id, &item.card_id, &item.unit_key, &item.kind, new_unit_root, item.game_hint.as_deref())?;
    let snapshot_id = match db.snapshot_with_hash(unit_id, &manifest.unit_hash)? {
        Some(id) => id,
        None => db.insert_snapshot_detached(unit_id, &manifest, &format!("from server (version {})", item.version_id))?,
    };
    Ok(Fetched { item: item.clone(), unit_id, snapshot_id, blobs_downloaded: downloaded })
}

/// After the caller restored `f.snapshot_id` (or found the disk already identical): both sides now
/// agree on this version.
pub fn record_applied(db: &mut StateDb, f: &Fetched) -> Result<(), RemoteError> {
    db.mark_synced(f.unit_id, f.snapshot_id, f.item.server_unit_id, f.item.version_id)?;
    Ok(())
}
