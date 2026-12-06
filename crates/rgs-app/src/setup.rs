// SPDX-License-Identifier: AGPL-3.0-or-later
//! First-run setup (ADR-0005): which PCSX2 data folder RetroGameSync manages.
//!
//! The choice is stored in RetroGameSync's own state database, never in PCSX2's files. Until the
//! user has confirmed a folder, front ends must not back up or change anything. Everything here
//! only reads PCSX2 data (existence checks and the read-only scan).

use crate::State;
use rgs_pcsx2::config::{resolve_data_root, DataRootSource, LocateOptions};
use rgs_pcsx2::Pcsx2Adapter;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Settings key of the stored choice (JSON of [`RootChoice`]).
pub const SETTING_LOCATION: &str = "pcsx2_location";

/// How the PCSX2 data folder is found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "mode", content = "path")]
pub enum RootChoice {
    /// PCSX2's standard folder (Windows: Documents\PCSX2), resolved like PCSX2 does on every start.
    Default,
    /// Portable PCSX2: the folder that contains the PCSX2 program and `portable.ini`/`portable.txt`.
    Portable(PathBuf),
    /// A data folder chosen by the user.
    Folder(PathBuf),
}

/// Locate options for a choice. `default_override` replaces the standard folder (tests only).
pub fn options_for(choice: &RootChoice, default_override: Option<&Path>) -> LocateOptions {
    match choice {
        RootChoice::Default => LocateOptions { data_root: default_override.map(Path::to_path_buf), ..Default::default() },
        RootChoice::Portable(exe_dir) => LocateOptions { exe_dir: Some(exe_dir.clone()), ..Default::default() },
        RootChoice::Folder(p) => LocateOptions { data_root: Some(p.clone()), ..Default::default() },
    }
}

pub fn stored_choice(st: &State) -> Result<Option<RootChoice>, String> {
    match st.db.setting(SETTING_LOCATION).map_err(|e| e.to_string())? {
        None => Ok(None),
        Some(json) => serde_json::from_str(&json).map(Some).map_err(|e| format!("stored PCSX2 folder setting is invalid: {e}")),
    }
}

pub fn store_choice(st: &State, choice: &RootChoice) -> Result<(), String> {
    let json = serde_json::to_string(choice).map_err(|e| e.to_string())?;
    st.db.set_setting(SETTING_LOCATION, &json).map_err(|e| e.to_string())
}

/// A possible PCSX2 data folder, as checked (read-only).
#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub choice: RootChoice,
    pub data_root: PathBuf,
    pub exists: bool,
    /// `inis/PCSX2.ini` is there (PCSX2 has run with this folder).
    pub has_settings: bool,
    /// Memory cards found (files and folders in the memory card folder).
    pub cards: usize,
    /// Games can be started with this folder (PCSX2 can only be pointed at a folder named `PCSX2`).
    pub can_launch: bool,
}

impl Candidate {
    /// Worth offering / accepting: the folder exists and looks like a PCSX2 data folder.
    pub fn usable(&self) -> bool {
        self.exists && (self.has_settings || self.cards > 0)
    }
}

pub fn check(choice: RootChoice, default_override: Option<&Path>) -> Option<Candidate> {
    let opts = options_for(&choice, default_override);
    let (root, source) = resolve_data_root(&opts)?;
    let exists = root.is_dir();
    let has_settings = root.join("inis").join("PCSX2.ini").is_file();
    let cards = if exists { Pcsx2Adapter::locate(&opts).map(|a| a.scan().cards.len()).unwrap_or(0) } else { 0 };
    let can_launch = match source {
        DataRootSource::Explicit | DataRootSource::DataPathArg => root.file_name().is_some_and(|n| n == "PCSX2"),
        DataRootSource::OsDefault | DataRootSource::Portable => true,
    };
    Some(Candidate { choice, data_root: root, exists, has_settings, cards, can_launch })
}

/// What the setup screen offers: the standard folder, and a portable PCSX2 next to `pcsx2_exe`.
pub fn candidates(default_override: Option<&Path>, pcsx2_exe: Option<&Path>) -> Vec<Candidate> {
    let mut out = Vec::new();
    if let Some(c) = check(RootChoice::Default, default_override) {
        out.push(c);
    }
    if let Some(dir) = pcsx2_exe.and_then(Path::parent) {
        if dir.join("portable.ini").is_file() || dir.join("portable.txt").is_file() {
            if let Some(c) = check(RootChoice::Portable(dir.to_path_buf()), None) {
                out.push(c);
            }
        }
    }
    out
}

/// A folder the user picked: the data folder itself, or a folder that contains `PCSX2`.
pub fn check_picked(dir: &Path) -> Option<Candidate> {
    let direct = check(RootChoice::Folder(dir.to_path_buf()), None)?;
    if direct.usable() {
        return Some(direct);
    }
    let nested = check(RootChoice::Folder(dir.join("PCSX2")), None)?;
    Some(if nested.usable() { nested } else { direct })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rgs-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn choice_round_trips_as_json() {
        for c in [RootChoice::Default, RootChoice::Portable("C:/emu".into()), RootChoice::Folder("D:/x/PCSX2".into())] {
            let s = serde_json::to_string(&c).unwrap();
            assert_eq!(serde_json::from_str::<RootChoice>(&s).unwrap(), c);
        }
    }

    #[test]
    fn picked_parent_folder_finds_nested_pcsx2() {
        let base = tmp("nested");
        let root = base.join("PCSX2");
        std::fs::create_dir_all(root.join("inis")).unwrap();
        std::fs::write(root.join("inis").join("PCSX2.ini"), "[Folders]\n").unwrap();
        let c = check_picked(&base).unwrap();
        assert_eq!(c.data_root, root);
        assert!(c.usable() && c.can_launch);
        // An empty folder is not usable; a folder not named PCSX2 cannot be launched.
        let empty = tmp("empty");
        assert!(!check_picked(&empty).unwrap().usable());
        let odd = tmp("odd");
        std::fs::create_dir_all(odd.join("inis")).unwrap();
        std::fs::write(odd.join("inis").join("PCSX2.ini"), "").unwrap();
        let c = check_picked(&odd).unwrap();
        assert!(c.usable() && !c.can_launch);
        for d in [base, empty, odd] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn default_choice_uses_override_in_tests() {
        let o = options_for(&RootChoice::Default, Some(Path::new("C:/RGS-Test/x/PCSX2")));
        assert_eq!(o.data_root.as_deref(), Some(Path::new("C:/RGS-Test/x/PCSX2")));
        assert!(options_for(&RootChoice::Default, None).data_root.is_none());
    }
}
