// SPDX-License-Identifier: AGPL-3.0-or-later
//! An authenticated connection: challenge, signature, short-lived bearer token (ADR-0006).

use crate::http::{check, parse, Body, Http};
use crate::{keys, RemoteError};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use rgs_core::db::{RemoteServer, StateDb};
use rgs_protocol::api::{ChallengeRequest, ChallengeResponse, DeviceInfo, TokenRequest, TokenResponse};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::Path;

pub struct Session {
    http: Http,
    server: RemoteServer,
    key: SigningKey,
    token: Option<String>,
}

impl Session {
    /// Opens the session for the paired server of this state folder.
    pub fn open(db: &StateDb, state_dir: &Path) -> Result<Self, RemoteError> {
        let server = db.remote_server()?.ok_or(RemoteError::NotPaired)?;
        let key = keys::load(state_dir).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => RemoteError::NotPaired,
            _ => RemoteError::Io(e),
        })?;
        Ok(Session { http: Http::new(&server.url)?, server, key, token: None })
    }

    pub fn server(&self) -> &RemoteServer {
        &self.server
    }

    fn authenticate(&mut self) -> Result<(), RemoteError> {
        let device_id = self.server.device_id.clone();
        let (status, body) = self.http.send("POST", "/device-auth/challenge", None, Body::json(&ChallengeRequest { device_id: device_id.clone() })?)?;
        if status == 401 || status == 403 {
            return Err(RemoteError::DeviceRevoked);
        }
        let ch: ChallengeResponse = parse(&check(status, body)?)?;
        let sig = self.key.sign(&rgs_protocol::device_auth_message(&device_id, &ch.nonce));
        let req = TokenRequest { device_id, nonce: ch.nonce, signature: STANDARD.encode(sig.to_bytes()) };
        let (status, body) = self.http.send("POST", "/device-auth/token", None, Body::json(&req)?)?;
        if status == 401 || status == 403 {
            return Err(RemoteError::DeviceRevoked);
        }
        let t: TokenResponse = parse(&check(status, body)?)?;
        self.token = Some(t.access_token);
        Ok(())
    }

    /// Sends an authenticated request. On `401` the token is renewed once and the request repeated
    /// (every API call is idempotent). Returns the raw status and body.
    pub fn send_raw<'b>(&mut self, method: &str, path: &str, body: impl Fn() -> Result<Body<'b>, RemoteError>) -> Result<(u16, Vec<u8>), RemoteError> {
        for attempt in 0..2 {
            if self.token.is_none() {
                self.authenticate()?;
            }
            let (status, bytes) = self.http.send(method, path, self.token.as_deref(), body()?)?;
            if status == 401 && attempt == 0 {
                self.token = None;
                continue;
            }
            return Ok((status, bytes));
        }
        Err(RemoteError::DeviceRevoked)
    }

    pub fn get<R: DeserializeOwned>(&mut self, path: &str) -> Result<R, RemoteError> {
        let (s, b) = self.send_raw("GET", path, || Ok(Body::Empty))?;
        parse(&check(s, b)?)
    }

    pub fn post<T: Serialize, R: DeserializeOwned>(&mut self, path: &str, v: &T) -> Result<R, RemoteError> {
        let (s, b) = self.send_raw("POST", path, || Body::json(v))?;
        parse(&check(s, b)?)
    }

    /// This device as the server sees it (confirmation state, remote launch switch).
    pub fn device_info(&mut self) -> Result<DeviceInfo, RemoteError> {
        self.get("/device")
    }
}
