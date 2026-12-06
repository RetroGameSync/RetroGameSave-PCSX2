// SPDX-License-Identifier: AGPL-3.0-or-later
//! PCSX2 adapter for RetroGameSync.
//!
//! Independent reimplementation based on the analysis in `docs/architecture-proposal.md`
//! and the runtime results in `docs/phase0/results.md`. No PCSX2 source code is used.
//! Phase 1 M1/M2: read-only — locating the data root, reading settings, discovering cards
//! and sync units, and validating them. Nothing here writes to PCSX2 data.

pub mod config;
pub mod discover;
pub mod format;
pub mod gamelist;
pub mod iconsys;
pub mod ini;
pub mod launch;
pub mod mcfs;
pub mod process;
pub mod validate;

use config::{resolve_data_root, resolve_paths, LocateOptions, Pcsx2Paths};
use discover::{scan, ScanReport, ADAPTER_ID};
use ini::Ini;
use rgs_adapter_api::{AdapterError, Discovery, EmulatorAdapter};

pub struct Pcsx2Adapter {
    pub paths: Pcsx2Paths,
    base_ini: Option<Ini>,
}

impl Pcsx2Adapter {
    pub fn locate(opts: &LocateOptions) -> Result<Self, AdapterError> {
        let (root, source) =
            resolve_data_root(opts).ok_or_else(|| AdapterError::Config("could not determine the PCSX2 data folder".into()))?;
        let (paths, base_ini) =
            resolve_paths(root.clone(), source).map_err(|e| AdapterError::Io { path: root.join("inis").join("PCSX2.ini"), source: e })?;
        Ok(Self { paths, base_ini })
    }

    /// Full scan including card and slot details.
    pub fn scan(&self) -> ScanReport {
        scan(&self.paths, self.base_ini.as_ref())
    }
}

impl EmulatorAdapter for Pcsx2Adapter {
    fn id(&self) -> &'static str {
        ADAPTER_ID
    }

    fn discover(&self) -> Result<Discovery, AdapterError> {
        Ok(self.scan().discovery)
    }
}
