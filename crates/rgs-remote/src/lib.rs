// SPDX-License-Identifier: AGPL-3.0-or-later
//! Optional sync with a self-hosted RetroGameSync server (ADR-0006).
//!
//! - Nothing here runs unless the user paired this state folder with a server. Without a pairing
//!   RetroGameSync works exactly as before (local only).
//! - This crate only **reads** the local snapshot store and writes sync bookkeeping to the state
//!   database. It never writes into an emulator folder; bringing a server version onto the device
//!   goes through the normal staged, verified, journaled restore of the front end ([`pull`]).
//! - Pairing: the code is shown on this device and entered in the browser. The device then signs
//!   a server challenge with its own Ed25519 key, which never leaves the state folder.

pub mod error;
pub mod http;
pub mod keys;
pub mod pairing;
pub mod pull;
pub mod push;
pub mod session;

pub use error::RemoteError;
pub use pairing::{start_pairing, unpair, PairingPoll, PendingPairing};
pub use pull::{fetch, plan_pull, record_applied, Fetched, PullItem, PullPlan, PullSkip};
pub use push::{push_all, PushLine, PushOutcome, PushReport};
pub use session::Session;
