// SPDX-License-Identifier: AGPL-3.0-or-later
//! Minimal blocking HTTP layer over `ureq` with the platform's TLS and trust store.
//!
//! Tokens are sent only in the `Authorization` header and never logged or put into errors.

use crate::RemoteError;
use rgs_protocol::api::ErrorBody;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::time::Duration;
use ureq::http::Request;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// Largest response body accepted (a blob may be large; JSON answers are small).
const MAX_BODY: u64 = 512 * 1024 * 1024;

/// Checks and normalizes a server address: `https://host[:port][/prefix]`. Plain `http://` is only
/// accepted for this machine (`localhost`, `127.0.0.1`, `[::1]`), because device tokens would
/// otherwise travel unencrypted.
pub fn normalize_url(url: &str) -> Result<String, RemoteError> {
    let url = url.trim().trim_end_matches('/');
    let (scheme, rest) = url.split_once("://").ok_or_else(|| RemoteError::BadUrl("expected https://…".into()))?;
    let scheme = scheme.to_ascii_lowercase();
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) || rest.contains(['?', '#', '@', '\\']) {
        return Err(RemoteError::BadUrl("the address must be like https://saves.example.org".into()));
    }
    let authority = rest.split('/').next().unwrap_or_default();
    let host =
        if let Some(v6) = authority.strip_prefix('[') { v6.split(']').next().unwrap_or_default() } else { authority.split(':').next().unwrap_or_default() };
    if host.is_empty() {
        return Err(RemoteError::BadUrl("missing host name".into()));
    }
    match scheme.as_str() {
        "https" => {}
        "http" if is_loopback(host) => {}
        "http" => return Err(RemoteError::BadUrl("plain http is only allowed for this machine; put the server behind HTTPS".into())),
        _ => return Err(RemoteError::BadUrl(format!("unsupported scheme '{scheme}'"))),
    }
    Ok(format!("{scheme}://{rest}"))
}

fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "::1" || host.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_loopback())
}

pub struct Http {
    base: String,
    agent: ureq::Agent,
}

/// A request body.
pub enum Body<'a> {
    Empty,
    Json(Vec<u8>),
    Bytes(&'a [u8]),
}

impl<'a> Body<'a> {
    pub fn json<T: Serialize>(v: &T) -> Result<Self, RemoteError> {
        serde_json::to_vec(v).map(Body::Json).map_err(|e| RemoteError::Protocol(e.to_string()))
    }
}

impl Http {
    pub fn new(url: &str) -> Result<Self, RemoteError> {
        let base = normalize_url(url)?;
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(300)))
            .max_redirects(0)
            .tls_config(tls)
            .user_agent(concat!("RetroGameSync/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Ok(Http { base, agent })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Sends a request to `/api/v1{path}`. Returns status and body; transport errors only as `Err`.
    pub fn send(&self, method: &str, path: &str, token: Option<&str>, body: Body<'_>) -> Result<(u16, Vec<u8>), RemoteError> {
        let mut b = Request::builder().method(method).uri(format!("{}/api/v1{path}", self.base)).header("Accept", "application/json");
        if let Some(t) = token {
            b = b.header("Authorization", format!("Bearer {t}"));
        }
        let res = match body {
            Body::Empty => self.agent.run(built(b.body(()))?),
            Body::Json(v) => self.agent.run(built(b.header("Content-Type", "application/json").body(v))?),
            Body::Bytes(v) => self.agent.run(built(b.header("Content-Type", "application/octet-stream").body(v))?),
        };
        let mut resp = res.map_err(|e| RemoteError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        let bytes = resp.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(|e| RemoteError::Network(e.to_string()))?;
        Ok((status, bytes))
    }
}

fn built<T>(r: Result<Request<T>, ureq::http::Error>) -> Result<Request<T>, RemoteError> {
    r.map_err(|e| RemoteError::Protocol(format!("request: {e}")))
}

/// Turns a non-2xx answer into [`RemoteError::Api`].
pub fn check(status: u16, body: Vec<u8>) -> Result<Vec<u8>, RemoteError> {
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let (code, message) = match serde_json::from_slice::<ErrorBody>(&body) {
        Ok(e) => (e.code, e.message),
        Err(_) => (format!("http_{status}"), String::from_utf8_lossy(&body).chars().take(200).collect()),
    };
    Err(RemoteError::Api { status, code, message, body })
}

pub fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, RemoteError> {
    serde_json::from_slice(body).map_err(|e| RemoteError::Protocol(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(normalize_url(" https://saves.example.org/ ").unwrap(), "https://saves.example.org");
        assert_eq!(normalize_url("HTTPS://x.org:8443/rgs").unwrap(), "https://x.org:8443/rgs");
        assert_eq!(normalize_url("http://127.0.0.1:8080").unwrap(), "http://127.0.0.1:8080");
        assert!(normalize_url("http://localhost:8080").is_ok());
        assert!(normalize_url("http://[::1]:8080").is_ok());
        for bad in [
            "http://192.168.1.5:8080",
            "http://127.evil.org",
            "http://127.0.0.evil",
            "ftp://x",
            "saves.example.org",
            "https://user@x.org",
            "https://x.org/?a",
            "https://",
        ] {
            assert!(normalize_url(bad).is_err(), "{bad}");
        }
    }
}
