// SPDX-License-Identifier: AGPL-3.0-or-later
//! Provisional PCSX2 process detection (plan M5 will replace this with a proper quiescence gate
//! that also matches executable paths and holds a session lock).
//!
//! Detection is by process name: any process whose image name starts with `pcsx2`
//! (case-insensitive), e.g. `pcsx2-qt.exe` (Phase 0: 2.8.2 on Windows) [R].
//! Errs on the safe side: if the process list cannot be read, the caller must assume PCSX2 runs.

use std::io;
use std::process::Command;

fn is_pcsx2_name(name: &str) -> bool {
    name.trim().trim_matches('"').to_ascii_lowercase().starts_with("pcsx2")
}

/// Names of running PCSX2 processes.
pub fn running_pcsx2() -> io::Result<Vec<String>> {
    #[cfg(windows)]
    let out = {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: without it, a windowed program (the desktop app) gets a console
        // window flashing up for every check.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("tasklist").args(["/FO", "CSV", "/NH"]).creation_flags(CREATE_NO_WINDOW).output()?
    };
    #[cfg(not(windows))]
    let out = Command::new("ps").args(["-A", "-o", "comm="]).output()?;
    if !out.status.success() {
        return Err(io::Error::new(io::ErrorKind::Other, "process list command failed"));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .lines()
        .filter_map(|l| {
            #[cfg(windows)]
            let name = l.split(',').next().unwrap_or("");
            #[cfg(not(windows))]
            let name = l.rsplit('/').next().unwrap_or("");
            is_pcsx2_name(name).then(|| name.trim().trim_matches('"').to_string())
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(is_pcsx2_name("\"pcsx2-qt.exe\""));
        assert!(is_pcsx2_name("PCSX2.exe"));
        assert!(!is_pcsx2_name("explorer.exe"));
        assert!(!is_pcsx2_name("rgs.exe"));
    }

    #[test]
    fn listing_works() {
        running_pcsx2().expect("process list must be readable on test machines");
    }
}
