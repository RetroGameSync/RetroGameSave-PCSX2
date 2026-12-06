// SPDX-License-Identifier: AGPL-3.0-or-later
//! Resolution of the PCSX2 data root, folders and memory card slot configuration.
//!
//! Behaviour reimplemented from the documented analysis (architecture-proposal §2.2):
//! - Data root priority: portable mode (`portable.ini`/`portable.txt` next to the executable,
//!   data root = exe dir + trimmed contents of `portable.txt`) > `-datapath <dir>` (`<dir>/PCSX2`)
//!   > OS default (Windows: Known Folder "Documents"\PCSX2; Linux: `$XDG_CONFIG_HOME/PCSX2` if
//!   absolute, else `~/.config/PCSX2`; macOS: `~/Library/Application Support/PCSX2`).
//!   Reference: `pcsx2/Pcsx2Config.cpp` `EmuFolders::SetDataDirectory`, `ShouldUsePortableMode`,
//!   `GetPortableModePath` [V].
//! - `[Folders] MemoryCards` / `GameSettings`: absolute, or relative to the data root;
//!   defaults `memcards` / `gamesettings` (`LoadPathFromSettings`) [V].
//! - Slots: `[MemoryCards] Slot{1,2}_Enable/_Filename`, `Multitap{1,2}_Slot{2,3,4}_Enable/_Filename`;
//!   defaults `Mcd001.ps2`, `Mcd002.ps2` (enabled) and `Mcd-Multitap{p}-Slot{nn}.ps2` (disabled)
//!   (`Pcsx2Config::LoadSaveMemcards`, `FileMcd_GetDefaultName`) [V].
//! - Per-game INIs in the game-settings folder may override slot keys (layered settings) [V].

use crate::ini::Ini;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DataRootSource {
    /// Given explicitly by the user/caller (e.g. `rgs --data-root`).
    Explicit,
    /// Equivalent of PCSX2's `-datapath <dir>`: `<dir>/PCSX2`.
    DataPathArg,
    /// `portable.ini` / `portable.txt` next to the PCSX2 executable.
    Portable,
    /// OS default location.
    OsDefault,
}

/// How to locate the data root.
#[derive(Debug, Clone, Default)]
pub struct LocateOptions {
    /// Use this directory as the data root directly.
    pub data_root: Option<PathBuf>,
    /// Mimic PCSX2 `-datapath <dir>`.
    pub datapath_arg: Option<PathBuf>,
    /// Directory containing the PCSX2 executable (for portable-mode detection).
    pub exe_dir: Option<PathBuf>,
}

/// Returns the data root and how it was found. Does not check that it exists.
pub fn resolve_data_root(opts: &LocateOptions) -> Option<(PathBuf, DataRootSource)> {
    if let Some(root) = &opts.data_root {
        return Some((root.clone(), DataRootSource::Explicit));
    }
    if let Some(exe_dir) = &opts.exe_dir {
        let ini = exe_dir.join("portable.ini");
        let txt = exe_dir.join("portable.txt");
        if ini.is_file() || txt.is_file() {
            let rel = std::fs::read_to_string(&txt).unwrap_or_default();
            let rel = rel.trim();
            let root = if rel.is_empty() { exe_dir.clone() } else { exe_dir.join(rel) };
            return Some((root, DataRootSource::Portable));
        }
    }
    if let Some(dp) = &opts.datapath_arg {
        return Some((dp.join("PCSX2"), DataRootSource::DataPathArg));
    }
    os_default_data_root().map(|p| (p, DataRootSource::OsDefault))
}

#[cfg(windows)]
fn os_default_data_root() -> Option<PathBuf> {
    // dirs::document_dir uses SHGetKnownFolderPath(FOLDERID_Documents), so redirected
    // Documents folders (e.g. into a OneDrive tree) resolve exactly as PCSX2 resolves them.
    dirs::document_dir().map(|d| d.join("PCSX2"))
}

#[cfg(target_os = "macos")]
fn os_default_data_root() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join("Library/Application Support/PCSX2"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn os_default_data_root() -> Option<PathBuf> {
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        let x = PathBuf::from(x);
        if x.is_absolute() {
            return Some(x.join("PCSX2"));
        }
    }
    dirs::home_dir().map(|h| h.join(".config").join("PCSX2"))
}

/// One memory card slot as configured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SlotConfig {
    /// PCSX2 slot index 0..8 (0/1 = main slots, 2..8 multitap).
    pub index: u8,
    /// User-facing name, e.g. `"Slot 1"`, `"Multitap 1 Slot 2"`.
    pub label: String,
    pub enabled: bool,
    /// Filename relative to the memcards folder (as stored by PCSX2).
    pub filename: String,
}

/// INI key prefix for a slot index, e.g. `Slot1`, `Multitap1_Slot2`.
pub fn slot_key_prefix(index: u8) -> String {
    match index {
        0 | 1 => format!("Slot{}", index + 1),
        2..=4 => format!("Multitap1_Slot{}", index), // mtap port 1, mtap slot = index-1, key uses +1
        5..=7 => format!("Multitap2_Slot{}", index - 3),
        _ => unreachable!("PCSX2 has 8 memory card slots"),
    }
}

fn slot_label(index: u8) -> String {
    match index {
        0 | 1 => format!("Slot {}", index + 1),
        2..=4 => format!("Multitap 1 Slot {}", index),
        _ => format!("Multitap 2 Slot {}", index - 3),
    }
}

/// Default filename for a slot (`FileMcd_GetDefaultName`).
pub fn default_slot_filename(index: u8) -> String {
    match index {
        0 | 1 => format!("Mcd{:03}.ps2", index + 1),
        2..=4 => format!("Mcd-Multitap1-Slot{:02}.ps2", index),
        _ => format!("Mcd-Multitap2-Slot{:02}.ps2", index - 3),
    }
}

/// Reads the 8 slots from `base`, optionally layered with a per-game INI (`overlay` wins).
pub fn read_slots(base: Option<&Ini>, overlay: Option<&Ini>) -> Vec<SlotConfig> {
    (0u8..8)
        .map(|i| {
            let p = slot_key_prefix(i);
            let ek = format!("{p}_Enable");
            let fk = format!("{p}_Filename");
            let lookup_bool = |k: &str| overlay.and_then(|o| o.get_bool("MemoryCards", k)).or_else(|| base.and_then(|b| b.get_bool("MemoryCards", k)));
            let lookup_str = |k: &str| overlay.and_then(|o| o.get("MemoryCards", k)).or_else(|| base.and_then(|b| b.get("MemoryCards", k))).map(str::to_string);
            SlotConfig {
                index: i,
                label: slot_label(i),
                enabled: lookup_bool(&ek).unwrap_or(i < 2),
                filename: lookup_str(&fk).unwrap_or_else(|| default_slot_filename(i)),
            }
        })
        .collect()
}

/// Resolved PCSX2 locations for one data root.
#[derive(Debug, Clone, Serialize)]
pub struct Pcsx2Paths {
    pub data_root: PathBuf,
    pub source: DataRootSource,
    pub ini_path: PathBuf,
    pub ini_found: bool,
    pub memcards_dir: PathBuf,
    pub gamesettings_dir: PathBuf,
    /// `[Folders] Cache` (default `cache`), holds `gamelist.cache` (`Pcsx2Config.cpp:2341`) [V].
    pub cache_dir: PathBuf,
}

fn folder_setting(ini: Option<&Ini>, data_root: &Path, key: &str, default: &str) -> PathBuf {
    let v = ini.and_then(|i| i.get("Folders", key)).filter(|v| !v.is_empty()).unwrap_or(default);
    let p = PathBuf::from(v);
    if p.is_absolute() { p } else { data_root.join(p) }
}

/// Resolves folders from the base INI (`<data_root>/inis/PCSX2.ini`). Read-only.
pub fn resolve_paths(data_root: PathBuf, source: DataRootSource) -> std::io::Result<(Pcsx2Paths, Option<Ini>)> {
    let ini_path = data_root.join("inis").join("PCSX2.ini");
    let ini = Ini::load(&ini_path)?;
    let paths = Pcsx2Paths {
        memcards_dir: folder_setting(ini.as_ref(), &data_root, "MemoryCards", "memcards"),
        gamesettings_dir: folder_setting(ini.as_ref(), &data_root, "GameSettings", "gamesettings"),
        cache_dir: folder_setting(ini.as_ref(), &data_root, "Cache", "cache"),
        ini_found: ini.is_some(),
        ini_path,
        data_root,
        source,
    };
    Ok((paths, ini))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_keys_and_defaults_match_pcsx2() {
        let keys: Vec<String> = (0..8).map(slot_key_prefix).collect();
        assert_eq!(
            keys,
            ["Slot1", "Slot2", "Multitap1_Slot2", "Multitap1_Slot3", "Multitap1_Slot4", "Multitap2_Slot2", "Multitap2_Slot3", "Multitap2_Slot4"]
        );
        let names: Vec<String> = (0..8).map(default_slot_filename).collect();
        assert_eq!(names[0], "Mcd001.ps2");
        assert_eq!(names[1], "Mcd002.ps2");
        assert_eq!(names[2], "Mcd-Multitap1-Slot02.ps2");
        assert_eq!(names[7], "Mcd-Multitap2-Slot04.ps2");
    }

    #[test]
    fn defaults_without_ini() {
        let s = read_slots(None, None);
        assert!(s[0].enabled && s[1].enabled);
        assert!(s[2..].iter().all(|x| !x.enabled));
    }

    #[test]
    fn overlay_wins_over_base() {
        let base = Ini::parse("[MemoryCards]\nSlot1_Filename = A.ps2\nSlot2_Enable = false\n");
        let game = Ini::parse("[MemoryCards]\nSlot1_Filename = B.ps2\n");
        let s = read_slots(Some(&base), Some(&game));
        assert_eq!(s[0].filename, "B.ps2");
        assert!(!s[1].enabled); // from base
    }

    #[test]
    fn explicit_root_wins() {
        let o = LocateOptions { data_root: Some("X".into()), datapath_arg: Some("Y".into()), exe_dir: None };
        assert_eq!(resolve_data_root(&o).unwrap(), (PathBuf::from("X"), DataRootSource::Explicit));
    }

    #[test]
    fn datapath_appends_pcsx2() {
        let o = LocateOptions { datapath_arg: Some("C:/T".into()), ..Default::default() };
        assert_eq!(resolve_data_root(&o).unwrap(), (PathBuf::from("C:/T").join("PCSX2"), DataRootSource::DataPathArg));
    }

    #[test]
    fn portable_beats_datapath() {
        let dir = std::env::temp_dir().join(format!("rgs-portable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("portable.txt"), "  data  \n").unwrap();
        let o = LocateOptions { exe_dir: Some(dir.clone()), datapath_arg: Some("C:/T".into()), ..Default::default() };
        assert_eq!(resolve_data_root(&o).unwrap(), (dir.join("data"), DataRootSource::Portable));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folder_settings_relative_and_absolute() {
        let root = PathBuf::from("R");
        let ini = Ini::parse("[Folders]\nMemoryCards = cards\n");
        assert_eq!(folder_setting(Some(&ini), &root, "MemoryCards", "memcards"), root.join("cards"));
        assert_eq!(folder_setting(None, &root, "GameSettings", "gamesettings"), root.join("gamesettings"));
        let abs = if cfg!(windows) { "C:\\abs" } else { "/abs" };
        let ini2 = Ini::parse(&format!("[Folders]\nMemoryCards = {abs}\n"));
        assert_eq!(folder_setting(Some(&ini2), &root, "MemoryCards", "memcards"), PathBuf::from(abs));
    }
}
