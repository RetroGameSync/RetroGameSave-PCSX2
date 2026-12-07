// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pairing (ADR-0006, server ADR-0003): the code is shown **on this device** and the user enters it
//! in the browser, never the reverse. The code is single-use and expires after a few minutes.

use crate::http::{check, parse, Body, Http};
use crate::{keys, RemoteError};
use ed25519_dalek::SigningKey;
use rgs_core::db::{now, RemoteServer, StateDb};
use rgs_protocol::api::{PairingStartRequest, PairingStartResponse, PairingState, PairingStatus};
use std::path::Path;

/// A started pairing. Holds the new key pair in memory until the user confirmed the code; the key
/// is written to disk only on success. Deliberately not `Debug`: it holds secrets.
pub struct PendingPairing {
    http: Http,
    device_name: String,
    key: SigningKey,
    pairing_id: String,
    /// The code to show to the user, e.g. `ABCD-EFGH`.
    pub code: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingPoll {
    /// The user has not entered the code yet.
    Waiting,
    /// Paired; the device key is stored and sync can start.
    Completed(RemoteServer),
    /// The code expired or was locked; start again (a new key pair is generated).
    Expired,
}

/// Starts pairing with the server at `url`. Refused if this state folder is already paired.
pub fn start_pairing(db: &StateDb, url: &str, device_name: &str) -> Result<PendingPairing, RemoteError> {
    if let Some(s) = db.remote_server()? {
        return Err(RemoteError::BadUrl(format!("already paired with {}; unpair first", s.url)));
    }
    let http = Http::new(url)?;
    let key = keys::generate()?;
    let req = PairingStartRequest { device_name: device_name.to_string(), public_key: keys::public_key_b64(&key) };
    let (status, body) = http.send("POST", "/pairing/start", None, Body::json(&req)?)?;
    let r: PairingStartResponse = parse(&check(status, body)?)?;
    Ok(PendingPairing { http, device_name: device_name.to_string(), key, pairing_id: r.pairing_id, code: r.code, expires_at: r.expires_at })
}

impl PendingPairing {
    pub fn server_url(&self) -> &str {
        self.http.base()
    }

    /// Asks the server whether the code was entered. On completion stores the key (first) and the
    /// pairing (second): a crash in between leaves an unused key file that the next pairing replaces.
    pub fn poll(&self, db: &StateDb, state_dir: &Path) -> Result<PairingPoll, RemoteError> {
        let (status, body) = self.http.send("GET", &format!("/pairing/{}", self.pairing_id), None, Body::Empty)?;
        if status == 404 {
            return Ok(PairingPoll::Expired);
        }
        let st: PairingStatus = parse(&check(status, body)?)?;
        match (st.state, st.device_id) {
            (PairingState::Pending, _) => Ok(PairingPoll::Waiting),
            (PairingState::Expired, _) => Ok(PairingPoll::Expired),
            (PairingState::Completed, None) => Err(RemoteError::Protocol("pairing completed without a device id".into())),
            (PairingState::Completed, Some(device_id)) => {
                keys::save(state_dir, &self.key)?;
                let server = RemoteServer { url: self.http.base().to_string(), device_id, device_name: self.device_name.clone(), paired_at: now() };
                db.set_remote_server(&server)?;
                Ok(PairingPoll::Completed(server))
            }
        }
    }
}

/// Forgets the server: sync bookkeeping and the device key. Local snapshots stay untouched. The
/// device should also be removed in the server's dashboard (the server cannot be told without a
/// valid key, and a removed key is useless anyway).
pub fn unpair(db: &mut StateDb, state_dir: &Path) -> Result<(), RemoteError> {
    db.clear_remote()?;
    keys::remove(state_dir)?;
    Ok(())
}
