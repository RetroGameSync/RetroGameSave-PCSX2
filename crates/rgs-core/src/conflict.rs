// SPDX-License-Identifier: AGPL-3.0-or-later
//! Three-way sync decision per unit (plan M4, AP §6.5).
//!
//! Inputs are unit content hashes: `base` = the version both sides last agreed on, `local` = the
//! unit on this device, `remote` = the newest version elsewhere. `None` means "does not exist".
//! Binary data is never merged. Deletions are never propagated automatically: they always need a
//! user decision, so the only copy of a save can never disappear through sync.

use crate::hash::Sha256Hex;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncDecision {
    /// Both sides have the same content (or neither has the unit).
    InSync,
    /// Only the local side changed: upload.
    PushLocal,
    /// Only the remote side changed: download, restore with pre-backup.
    PullRemote,
    /// The local unit was deleted, remote unchanged. Ask; never delete remotely by itself.
    LocalDeleted,
    /// The remote unit was deleted, local unchanged. Ask; never delete locally by itself.
    RemoteDeleted,
    /// Both sides changed differently (incl. modify-vs-delete): keep both, ask the user.
    Conflict,
}

pub fn decide(base: Option<&Sha256Hex>, local: Option<&Sha256Hex>, remote: Option<&Sha256Hex>) -> SyncDecision {
    use SyncDecision::*;
    if local == remote {
        return InSync;
    }
    if local == base {
        return if remote.is_none() { RemoteDeleted } else { PullRemote };
    }
    if remote == base {
        return if local.is_none() { LocalDeleted } else { PushLocal };
    }
    Conflict
}

#[cfg(test)]
mod tests {
    use super::SyncDecision::*;
    use super::*;

    fn h(s: &str) -> Sha256Hex {
        Sha256Hex::of_bytes(s.as_bytes())
    }

    #[test]
    fn exhaustive_table() {
        let (a, b, c) = (h("a"), h("b"), h("c"));
        let cases: &[(Option<&Sha256Hex>, Option<&Sha256Hex>, Option<&Sha256Hex>, SyncDecision)] = &[
            // base, local, remote
            (None, None, None, InSync),
            (None, Some(&a), None, PushLocal),        // new locally
            (None, None, Some(&a), PullRemote),       // new remotely
            (None, Some(&a), Some(&a), InSync),       // same new content on both
            (None, Some(&a), Some(&b), Conflict),     // created independently on both
            (Some(&a), Some(&a), Some(&a), InSync),
            (Some(&a), Some(&b), Some(&a), PushLocal),
            (Some(&a), Some(&a), Some(&b), PullRemote),
            (Some(&a), Some(&b), Some(&b), InSync),   // both made the same change
            (Some(&a), Some(&b), Some(&c), Conflict), // both changed differently
            (Some(&a), None, Some(&a), LocalDeleted),
            (Some(&a), Some(&a), None, RemoteDeleted),
            (Some(&a), None, Some(&b), Conflict),     // delete vs modify
            (Some(&a), Some(&b), None, Conflict),     // modify vs delete
            (Some(&a), None, None, InSync),           // deleted on both
        ];
        for (base, local, remote, want) in cases {
            assert_eq!(decide(*base, *local, *remote), *want, "base={base:?} local={local:?} remote={remote:?}");
        }
    }

    #[test]
    fn deletions_never_auto_propagate() {
        // Property: whenever exactly one side lacks the unit and the other has it, the decision
        // is never a silent push/pull of the deletion.
        let vals = [None, Some(h("a")), Some(h("b"))];
        for base in &vals {
            for local in &vals {
                for remote in &vals {
                    let d = decide(base.as_ref(), local.as_ref(), remote.as_ref());
                    if local.is_none() && remote.is_some() && d == PushLocal {
                        panic!("would delete remotely: {base:?} {local:?} {remote:?}");
                    }
                    if remote.is_none() && local.is_some() && d == PullRemote {
                        panic!("would delete locally: {base:?} {local:?} {remote:?}");
                    }
                }
            }
        }
    }
}
