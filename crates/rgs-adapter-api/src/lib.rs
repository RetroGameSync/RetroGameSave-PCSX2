// SPDX-License-Identifier: AGPL-3.0-or-later
//! Emulator-independent types shared by all RetroGameSync adapters.
//!
//! An adapter turns an emulator's on-disk save layout into a list of [`SaveUnit`]s.
//! A unit is the smallest thing that is versioned and synced as a whole
//! (architecture-proposal §6.3). The core never interprets emulator formats itself.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// What kind of save unit this is. Adapters may add variants over time; the core
/// treats every unit as an opaque set of files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitKind {
    /// One top-level save directory of a folder memory card, including sidecar files.
    FolderSaveDir,
    /// The card-level metadata of a folder memory card (e.g. `_pcsx2_superblock`).
    FolderCardMeta,
    /// A whole raw memory card image (e.g. `.ps2`, `.mcd`, PS1 card).
    RawImage,
    /// A whole memory card image without ECC (e.g. `.bin`, `.mc2`).
    NoEccImage,
    /// A crash leftover (e.g. PCSX2 `<card>.binx`) that may hold the newest data of its card.
    /// Backed up as a recovery version; never restored in place.
    CrashLeftover,
}

/// One file belonging to a unit, path relative to [`SaveUnit::root`] with `/` separators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnitFile {
    pub rel_path: String,
    pub size: u64,
}

/// A versioned, independently synced piece of save data.
#[derive(Debug, Clone, Serialize)]
pub struct SaveUnit {
    /// Adapter id, e.g. `"pcsx2"`.
    pub adapter: String,
    /// Stable card identifier within the adapter (e.g. the card file name).
    pub card_id: String,
    /// Stable unit identifier within the card (e.g. the save directory name).
    pub unit_key: String,
    pub kind: UnitKind,
    /// Directory the `files` are relative to.
    pub root: PathBuf,
    /// Files in deterministic (sorted) order.
    pub files: Vec<UnitFile>,
    /// Best-effort game identification, if the adapter could derive one.
    pub game_hint: Option<String>,
}

/// Severity of a validation or discovery finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    /// The unit must not be pushed or applied (quarantine, plan §4.4).
    Error,
}

/// A machine-readable finding with a human-readable message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    /// Stable code, e.g. `"pcsx2.orphan_temp_card"`.
    pub code: &'static str,
    pub message: String,
    pub path: Option<PathBuf>,
}

impl Finding {
    pub fn new(severity: Severity, code: &'static str, message: impl Into<String>) -> Self {
        Self { severity, code, message: message.into(), path: None }
    }
    pub fn at(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{:?}] {}: {}", self.severity, self.code, self.message)?;
        if let Some(p) = &self.path {
            write!(f, " ({})", p.display())?;
        }
        Ok(())
    }
}

/// Result of scanning one emulator installation/profile.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Discovery {
    pub units: Vec<SaveUnit>,
    pub findings: Vec<Finding>,
}

impl Discovery {
    /// True if any finding blocks syncing (e.g. a crash orphan that must be secured first).
    pub fn has_blocking_findings(&self) -> bool {
        self.findings.iter().any(|f| f.severity == Severity::Error)
    }
}

/// Error type for adapter operations.
#[derive(Debug)]
pub enum AdapterError {
    Io { path: PathBuf, source: std::io::Error },
    Config(String),
}

impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdapterError::Io { path, source } => write!(f, "I/O error at {}: {}", path.display(), source),
            AdapterError::Config(m) => write!(f, "configuration error: {m}"),
        }
    }
}

impl std::error::Error for AdapterError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AdapterError::Io { source, .. } => Some(source),
            AdapterError::Config(_) => None,
        }
    }
}

/// The contract every emulator adapter implements. Read-only operations only in Phase 1 M1/M2;
/// apply/restore operations are added with the snapshot store (M3/M4).
pub trait EmulatorAdapter {
    /// Stable adapter id, e.g. `"pcsx2"`.
    fn id(&self) -> &'static str;
    /// Enumerate all save units and report findings. Must never write to emulator data.
    fn discover(&self) -> Result<Discovery, AdapterError>;
}
