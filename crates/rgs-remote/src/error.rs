// SPDX-License-Identifier: AGPL-3.0-or-later
use std::fmt;

#[derive(Debug)]
pub enum RemoteError {
    /// The server address is not acceptable (e.g. plain HTTP to another machine).
    BadUrl(String),
    /// This state folder is not paired with a server.
    NotPaired,
    /// The server no longer accepts this device (removed in the dashboard). Pair again.
    DeviceRevoked,
    /// Connection problem; nothing on the server was changed by the failed request.
    Network(String),
    /// The server answered with an error. `code` is the server's stable error code.
    Api {
        status: u16,
        code: String,
        message: String,
        body: Vec<u8>,
    },
    /// The server's answer did not have the expected form.
    Protocol(String),
    Db(rgs_core::db::DbError),
    Io(std::io::Error),
}

impl RemoteError {
    pub fn code(&self) -> Option<&str> {
        match self {
            RemoteError::Api { code, .. } => Some(code),
            _ => None,
        }
    }
}

impl fmt::Display for RemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RemoteError::BadUrl(m) => write!(f, "server address not accepted: {m}"),
            RemoteError::NotPaired => write!(f, "not paired with a server (use `rgs server pair <url>`)"),
            RemoteError::DeviceRevoked => write!(f, "the server no longer accepts this device; it was removed or its account disabled. Unpair and pair again"),
            RemoteError::Network(m) => write!(f, "cannot reach the server: {m}"),
            RemoteError::Api { status, code, message, .. } => write!(f, "server error {status} {code}: {message}"),
            RemoteError::Protocol(m) => write!(f, "unexpected server answer: {m}"),
            RemoteError::Db(e) => write!(f, "state database error: {e}"),
            RemoteError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for RemoteError {}

impl From<rgs_core::db::DbError> for RemoteError {
    fn from(e: rgs_core::db::DbError) -> Self {
        RemoteError::Db(e)
    }
}

impl From<std::io::Error> for RemoteError {
    fn from(e: std::io::Error) -> Self {
        RemoteError::Io(e)
    }
}
