// SPDX-License-Identifier: AGPL-3.0-or-later
//! Upload of local versions to the server (ADR-0006, step "push only").
//!
//! For every local unit the three-way decision of [`rgs_core::conflict::decide`] is taken with
//! `base` = the version both sides last agreed on, `local` = the unit's head snapshot and
//! `remote` = the server's head. Only `PushLocal` and `Conflict` upload anything; a conflict is
//! stored on the server **next to** its head (`keep_both`), never over it. Deletions are never
//! propagated. Bytes come from the verified local snapshot store, never from the emulator folder,
//! so this runs safely while the emulator is open.

use crate::http::{check, parse, Body};
use crate::{RemoteError, Session};
use rgs_core::conflict::{decide, SyncDecision};
use rgs_core::db::{SnapshotRow, StateDb, UnitRow};
use rgs_core::store::Store;
use rgs_core::Sha256Hex;
use rgs_protocol::api::{CommitOutcome, CommitRequest, CommitResponse, ConflictBody, MissingBlobsRequest, MissingBlobsResponse, OnConflict, UnitSummary};
use rgs_protocol::UnitId;
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum PushOutcome {
    /// Uploaded; the server's head is now this device's version.
    Uploaded {
        version_id: i64,
        blobs_uploaded: usize,
    },
    /// Server and device already have the same content.
    InSync {
        version_id: i64,
    },
    /// Both sides changed: this device's version is stored on the server next to the head as an
    /// open conflict. Nothing was overwritten; the user decides.
    ConflictStored {
        version_id: i64,
        blobs_uploaded: usize,
    },
    /// Already stored as an open conflict earlier; waiting for the user's decision.
    ConflictPending {
        version_id: i64,
    },
    /// Only the server has a newer version (fetching it comes in a later step).
    RemoteNewer {
        version_id: i64,
    },
    /// Deleted locally but unchanged on the server; deletions are never propagated.
    LocalDeleted,
    /// Deleted on the server but unchanged here; not uploaded again without the user's decision.
    RemoteDeleted,
    /// The server's storage limit is reached; the version stays safe locally.
    LimitReached,
    Failed {
        error: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct PushLine {
    pub card_id: String,
    pub unit_key: String,
    #[serde(flatten)]
    pub outcome: PushOutcome,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PushReport {
    pub lines: Vec<PushLine>,
}

impl PushReport {
    pub fn count(&self, f: impl Fn(&PushOutcome) -> bool) -> usize {
        self.lines.iter().filter(|l| f(&l.outcome)).count()
    }
    pub fn failed(&self) -> usize {
        self.count(|o| matches!(o, PushOutcome::Failed { .. } | PushOutcome::LimitReached))
    }
}

fn hash(s: &rgs_protocol::Sha256Hex) -> Option<Sha256Hex> {
    Sha256Hex::parse(s.as_str())
}

/// Pushes every unit of profile `profile_id` (adapter `adapter`). Errors that concern one unit are
/// reported in its line; errors that make continuing pointless (network, revoked device) abort.
pub fn push_all(db: &mut StateDb, store: &Store, session: &mut Session, profile_id: i64, adapter: &str, note: &str) -> Result<PushReport, RemoteError> {
    let remote: Vec<UnitSummary> = session.get("/units")?;
    let remote: HashMap<(String, String, String), UnitSummary> =
        remote.into_iter().map(|u| ((u.unit.adapter.clone(), u.unit.card_id.clone(), u.unit.unit_key.clone()), u)).collect();
    let mut report = PushReport::default();
    for unit in db.units(profile_id)? {
        let summary = remote.get(&(adapter.to_string(), unit.card_id.clone(), unit.unit_key.clone()));
        let outcome = match push_unit(db, store, session, adapter, &unit, summary, note) {
            Ok(Some(o)) => o,
            Ok(None) => continue,
            Err(e @ (RemoteError::Network(_) | RemoteError::DeviceRevoked | RemoteError::NotPaired)) => return Err(e),
            Err(e) if e.code() == Some("upload_limit_reached") => PushOutcome::LimitReached,
            Err(e) => PushOutcome::Failed { error: e.to_string() },
        };
        report.lines.push(PushLine { card_id: unit.card_id.clone(), unit_key: unit.unit_key.clone(), outcome });
    }
    Ok(report)
}

fn push_unit(
    db: &mut StateDb,
    store: &Store,
    session: &mut Session,
    adapter: &str,
    unit: &UnitRow,
    summary: Option<&UnitSummary>,
    note: &str,
) -> Result<Option<PushOutcome>, RemoteError> {
    let local: Option<SnapshotRow> = db.head(unit.id)?;
    let base = db.base(unit.id)?;
    let sync = db.remote_unit(unit.id)?;
    let remote_head = summary.and_then(|s| s.head.as_ref());
    let remote_hash = remote_head.and_then(|h| hash(&h.unit_hash));
    let decision = decide(base.as_ref().map(|b| &b.unit_hash), local.as_ref().map(|l| &l.unit_hash), remote_hash.as_ref());
    let (Some(local), summary_or_none) = (local, summary) else {
        // No local version: nothing to upload (a never-snapshotted or deleted unit).
        return Ok(match decision {
            SyncDecision::LocalDeleted => Some(PushOutcome::LocalDeleted),
            _ => None,
        });
    };
    match decision {
        SyncDecision::InSync => {
            let (Some(s), Some(h)) = (summary_or_none, remote_head) else { return Ok(None) };
            if sync.base_version_id != Some(h.id) || base.as_ref().map(|b| b.id) != Some(local.id) {
                db.mark_synced(unit.id, local.id, s.id, h.id)?;
            }
            Ok(Some(PushOutcome::InSync { version_id: h.id }))
        }
        SyncDecision::PullRemote => Ok(Some(PushOutcome::RemoteNewer { version_id: remote_head.map(|h| h.id).unwrap_or_default() })),
        SyncDecision::LocalDeleted => Ok(Some(PushOutcome::LocalDeleted)),
        SyncDecision::RemoteDeleted => Ok(Some(PushOutcome::RemoteDeleted)),
        SyncDecision::Conflict if sync.conflict_hash.as_deref() == Some(local.unit_hash.as_str()) => {
            Ok(Some(PushOutcome::ConflictPending { version_id: sync.conflict_version_id.unwrap_or_default() }))
        }
        SyncDecision::PushLocal | SyncDecision::Conflict => {
            let on_conflict = if decision == SyncDecision::Conflict { OnConflict::KeepBoth } else { OnConflict::Reject };
            let base_version_id = if base.is_some() { sync.base_version_id } else { None };
            commit(db, store, session, adapter, unit, &local, base_version_id, on_conflict, note).map(Some)
        }
    }
}

/// Uploads the blobs `manifest` needs that the server does not have yet. Bytes are read from the
/// local store and verified against their hash on the way.
fn upload_missing(store: &Store, session: &mut Session, manifest: &rgs_core::UnitManifest) -> Result<usize, RemoteError> {
    let hashes: Vec<rgs_protocol::Sha256Hex> = manifest.files.iter().filter_map(|f| rgs_protocol::Sha256Hex::parse(f.sha256.as_str())).collect();
    let missing: MissingBlobsResponse = session.post("/blobs/missing", &MissingBlobsRequest { hashes })?;
    for h in &missing.missing {
        let local = Sha256Hex::parse(h.as_str()).ok_or_else(|| RemoteError::Protocol(format!("invalid hash {h}")))?;
        if !manifest.files.iter().any(|f| f.sha256 == local) {
            return Err(RemoteError::Protocol(format!("server asked for blob {h} that is not part of this version")));
        }
        let bytes = store.read_verified(&local)?;
        let (s, b) = session.send_raw("PUT", &format!("/blobs/{h}"), || Ok(Body::Bytes(&bytes)))?;
        check(s, b)?;
    }
    Ok(missing.missing.len())
}

#[allow(clippy::too_many_arguments)]
fn commit(
    db: &mut StateDb,
    store: &Store,
    session: &mut Session,
    adapter: &str,
    unit: &UnitRow,
    local: &SnapshotRow,
    base_version_id: Option<i64>,
    mut on_conflict: OnConflict,
    note: &str,
) -> Result<PushOutcome, RemoteError> {
    let manifest = db.manifest(local.id)?;
    let wire = rgs_protocol::UnitManifest::from_entries(
        manifest
            .files
            .iter()
            .map(|f| {
                rgs_protocol::Sha256Hex::parse(f.sha256.as_str())
                    .map(|sha256| rgs_protocol::FileEntry { rel_path: f.rel_path.clone(), size: f.size, sha256 })
                    .ok_or_else(|| RemoteError::Protocol(format!("invalid hash {}", f.sha256)))
            })
            .collect::<Result<Vec<_>, _>>()?,
    );
    if wire.unit_hash.as_str() != manifest.unit_hash.as_str() {
        // Both sides must compute the same canonical hash; never send a version that would differ.
        return Err(RemoteError::Protocol("unit hash of the wire manifest differs from the local one".into()));
    }
    let mut uploaded = upload_missing(store, session, &manifest)?;
    let mut req = CommitRequest {
        unit: UnitId { adapter: adapter.to_string(), card_id: unit.card_id.clone(), unit_key: unit.unit_key.clone() },
        kind: unit.kind.clone(),
        game_hint: unit.game_hint.clone(),
        display_name: None,
        base_version_id,
        manifest: wire,
        on_conflict,
        note: Some(note.to_string()),
    };
    // At most: one retry after a race (someone else pushed in between) and one after missing blobs.
    for _ in 0..3 {
        let (status, body) = session.send_raw("POST", "/units/commit", || Body::json(&req))?;
        match check(status, body) {
            Ok(b) => {
                let r: CommitResponse = parse(&b)?;
                return match r.outcome {
                    CommitOutcome::ConflictStored => {
                        db.mark_conflict_stored(unit.id, r.unit_id, &local.unit_hash, r.version.id)?;
                        Ok(PushOutcome::ConflictStored { version_id: r.version.id, blobs_uploaded: uploaded })
                    }
                    CommitOutcome::Created | CommitOutcome::Unchanged => {
                        if r.head.unit_hash.as_str() != local.unit_hash.as_str() {
                            return Err(RemoteError::Protocol("server head does not match the uploaded version".into()));
                        }
                        db.mark_synced(unit.id, local.id, r.unit_id, r.head.id)?;
                        Ok(if r.outcome == CommitOutcome::Created {
                            PushOutcome::Uploaded { version_id: r.head.id, blobs_uploaded: uploaded }
                        } else {
                            PushOutcome::InSync { version_id: r.head.id }
                        })
                    }
                };
            }
            Err(RemoteError::Api { code, body, .. }) if code == "conflict" && on_conflict == OnConflict::Reject => {
                // The server moved on since we looked: both sides changed. Keep both, never overwrite.
                let c: ConflictBody = parse(&body)?;
                let _ = c.head;
                on_conflict = OnConflict::KeepBoth;
                req.on_conflict = on_conflict;
            }
            Err(RemoteError::Api { code, .. }) if code == "missing_blobs" => {
                uploaded += upload_missing(store, session, &manifest)?;
            }
            Err(e) => return Err(e),
        }
    }
    Err(RemoteError::Protocol("the server did not accept the version after retries".into()))
}
