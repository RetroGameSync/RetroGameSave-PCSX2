// SPDX-License-Identifier: AGPL-3.0-or-later
//! Building the PCSX2 command line for launcher mode (Mode A, AP §5.1).
//!
//! Options used, all present in PCSX2 2.8.2 (`pcsx2-qt -help`, Phase 0 [R]):
//! - `-datapath <dir>`: data root becomes `<dir>/PCSX2` [R] (T0)
//! - `-batch`: PCSX2 exits when the VM stops, so the process exit marks the end of the session
//!   and all memory cards are closed and flushed [R] (T1a/T1b, T3)
//! - `-- <file>`: boot this disc image or ELF
//! `-gamecfg` is **not** used: it does not exist in 2.8.2 [R] (T7).

use crate::config::{DataRootSource, Pcsx2Paths};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Usual install location, if it exists.
pub fn default_exe() -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates: Vec<PathBuf> = std::env::var_os("ProgramFiles")
        .map(|p| vec![PathBuf::from(p).join("PCSX2").join("pcsx2-qt.exe")])
        .unwrap_or_default();
    #[cfg(target_os = "macos")]
    let candidates: Vec<PathBuf> = vec![PathBuf::from("/Applications/PCSX2.app/Contents/MacOS/PCSX2")];
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).map(|d| d.join("pcsx2-qt")).collect())
        .unwrap_or_default();
    candidates.into_iter().find(|p| p.is_file())
}

/// Arguments that make PCSX2 use exactly the data root RetroGameSync manages.
pub fn launch_args(paths: &Pcsx2Paths, game: Option<&Path>, extra: &[OsString]) -> Result<Vec<OsString>, String> {
    let mut args: Vec<OsString> = Vec::new();
    match paths.source {
        DataRootSource::DataPathArg | DataRootSource::Explicit => {
            let root = &paths.data_root;
            let named_pcsx2 = root.file_name().is_some_and(|n| n == "PCSX2");
            let parent = root.parent().filter(|p| !p.as_os_str().is_empty());
            match (named_pcsx2, parent) {
                (true, Some(p)) => {
                    args.push("-datapath".into());
                    args.push(p.as_os_str().to_owned());
                }
                _ => {
                    return Err(format!(
                        "PCSX2 can only be pointed at a data folder named 'PCSX2' (via -datapath); {} is not",
                        root.display()
                    ))
                }
            }
        }
        // PCSX2 finds these on its own; passing -datapath would override portable mode.
        DataRootSource::OsDefault | DataRootSource::Portable => {}
    }
    if game.is_some() {
        args.push("-batch".into());
    }
    args.extend(extra.iter().cloned());
    if let Some(g) = game {
        args.push("--".into());
        args.push(g.as_os_str().to_owned());
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(root: &str, source: DataRootSource) -> Pcsx2Paths {
        let r = PathBuf::from(root);
        Pcsx2Paths {
            ini_path: r.join("inis").join("PCSX2.ini"),
            ini_found: true,
            memcards_dir: r.join("memcards"),
            gamesettings_dir: r.join("gamesettings"),
            cache_dir: r.join("cache"),
            data_root: r,
            source,
        }
    }

    #[test]
    fn datapath_is_parent_of_pcsx2_folder() {
        let a = launch_args(&paths("C:/RGS-Test/run/PCSX2", DataRootSource::Explicit), Some(Path::new("D:/g.chd")), &[]).unwrap();
        assert_eq!(a, vec![OsString::from("-datapath"), "C:/RGS-Test/run".into(), "-batch".into(), "--".into(), "D:/g.chd".into()]);
    }

    #[test]
    fn os_default_needs_no_datapath() {
        let a = launch_args(&paths("C:/Users/x/Documents/PCSX2", DataRootSource::OsDefault), None, &["-fullscreen".into()]).unwrap();
        assert_eq!(a, vec![OsString::from("-fullscreen")]);
    }

    #[test]
    fn non_pcsx2_named_root_is_refused() {
        assert!(launch_args(&paths("C:/data/emu", DataRootSource::Explicit), None, &[]).is_err());
    }
}
