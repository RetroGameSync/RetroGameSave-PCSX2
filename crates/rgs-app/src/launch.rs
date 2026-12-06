// SPDX-License-Identifier: AGPL-3.0-or-later
//! Launcher (Mode A, AP §5.1): find the game for a save, then run a guarded PCSX2 session —
//! back up, start PCSX2 with `-batch`, wait for it to exit, back up again.
//!
//! The session holds the RetroGameSync lock from the first backup until the last one, so no
//! backup or restore can run while PCSX2 uses the cards. PCSX2 itself loads the save: a PS2 game
//! reads its saves through its own menu; there is no external "load this save" interface.

use crate::{lock_and_gate, profile_id, run_recovery, snapshot_all, Probe, SnapLine, State};
use rgs_core::restore::RecoveryAction;
use rgs_core::session::check_quiescent;
use rgs_core::snapshot::SnapshotOutcome;
use rgs_pcsx2::gamelist::{self, GameEntry};
use rgs_pcsx2::Pcsx2Adapter;
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const SETTING_PCSX2_EXE: &str = "pcsx2_exe";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameSource {
    /// Chosen by the user in RetroGameSync.
    Chosen,
    /// From PCSX2's own game list cache.
    Pcsx2GameList,
}

/// The game image a save would be played with.
#[derive(Debug, Clone, Serialize)]
pub struct GameRef {
    pub path: PathBuf,
    pub title: Option<String>,
    pub source: GameSource,
    /// Other matching images in PCSX2's game list (e.g. a second copy); the first one is used.
    pub alternatives: usize,
}

/// State of PCSX2's game list cache, for display.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "detail")]
pub enum GameListStatus {
    Loaded(usize),
    Missing,
    Unreadable(String),
}

/// Serial → game image, combining the user's choices with PCSX2's game list.
pub struct GameIndex {
    chosen: HashMap<String, PathBuf>,
    list: Vec<GameEntry>,
    pub status: GameListStatus,
}

impl GameIndex {
    pub fn load(st: &State, adapter: &Pcsx2Adapter) -> Result<Self, String> {
        let pid = profile_id(st, adapter)?;
        let chosen = st.db.game_files(pid).map_err(|e| e.to_string())?.into_iter().map(|(s, p)| (s, PathBuf::from(p))).collect();
        let (list, status) = match gamelist::load(&adapter.paths.cache_dir) {
            Ok(Some(l)) => {
                let n = l.len();
                (l, GameListStatus::Loaded(n))
            }
            Ok(None) => (Vec::new(), GameListStatus::Missing),
            Err(e) => (Vec::new(), GameListStatus::Unreadable(e)),
        };
        Ok(Self { chosen, list, status })
    }

    /// A chosen file wins if it still exists; otherwise the first existing PS2 disc in PCSX2's list.
    pub fn resolve(&self, serial: &str) -> Option<GameRef> {
        let key = serial.to_ascii_uppercase();
        let found = gamelist::find_by_serial(&self.list, &key);
        if let Some(p) = self.chosen.get(&key).filter(|p| p.is_file()) {
            let title = found.iter().find(|e| &e.path == p).map(|e| e.title.clone()).filter(|t| !t.is_empty());
            return Some(GameRef { path: p.clone(), title, source: GameSource::Chosen, alternatives: 0 });
        }
        let first = found.first()?;
        Some(GameRef {
            path: first.path.clone(),
            title: Some(first.title.clone()).filter(|t| !t.is_empty()),
            source: GameSource::Pcsx2GameList,
            alternatives: found.len() - 1,
        })
    }
}

/// One playable game for the games page.
#[derive(Debug, Clone, Serialize)]
pub struct GameView {
    pub serial: String,
    pub title: Option<String>,
    pub path: PathBuf,
    pub source: GameSource,
}

impl GameIndex {
    /// Every playable game: one entry per serial (the image `resolve` would use), plus games the
    /// user chose that PCSX2's list does not know. Only existing files; sorted by title, or by file
    /// name for games without a title (as the UI shows them; the full path would sort by folder).
    pub fn games(&self) -> Vec<GameView> {
        let mut serials: Vec<String> =
            self.list.iter().filter(|e| e.entry_type == gamelist::TYPE_PS2_DISC && !e.serial.is_empty()).map(|e| e.serial.to_ascii_uppercase()).collect();
        serials.extend(self.chosen.keys().cloned());
        serials.sort();
        serials.dedup();
        let mut out: Vec<GameView> =
            serials.into_iter().filter_map(|s| self.resolve(&s).map(|g| GameView { serial: s, title: g.title, path: g.path, source: g.source })).collect();
        out.sort_by_key(|g| {
            let name = g.title.clone().or_else(|| g.path.file_name().map(|n| n.to_string_lossy().into_owned()));
            (name.unwrap_or_else(|| g.path.to_string_lossy().into_owned()).to_lowercase(), g.serial.clone())
        });
        out
    }
}

/// PCSX2 program: explicit choice (argument), then the stored setting, then the usual location.
pub fn pcsx2_exe(st: &State, explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }
    if let Ok(Some(p)) = st.db.setting(SETTING_PCSX2_EXE) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    rgs_pcsx2::launch::default_exe()
}

pub const SETTING_LAUNCH_OPTIONS: &str = "pcsx2_launch_options";

/// PCSX2 start options chosen in the app (passed on every launch). Only PCSX2's own command-line
/// options; RetroGameSync never changes PCSX2's settings files. Resolution and upscaling have no
/// command-line option in PCSX2 (`pcsx2-qt/QtHost.cpp` `QtHost::ParseCommandLineOptions`) [V].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LaunchOptions {
    /// `-fullscreen`
    pub fullscreen: bool,
    /// `-fastboot` (skip the BIOS intro)
    pub fastboot: bool,
    /// `-bigpicture` (PCSX2's controller-friendly UI)
    pub bigpicture: bool,
    /// Further options, separated by spaces; `"…"` groups a value with spaces.
    pub extra: String,
}

/// Options that would change which data folder, game, or state PCSX2 uses, or that RetroGameSync
/// sets itself — not allowed as extra options (they could bypass the guarded session).
const FORBIDDEN_OPTIONS: &[&str] = &[
    "--",
    "-batch",
    "-portable",
    "-datapath",
    "-elf",
    "-disc",
    "-state",
    "-statefile",
    "-gameargs",
    "-testconfig",
    "-setupwizard",
    "-updatecleanup",
    "-help",
    "-version",
];

/// Splits `extra` like a simple command line: whitespace separates, double quotes group.
fn split_args(s: &str) -> Result<Vec<String>, String> {
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for ch in s.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if quoted {
        return Err("unclosed quote in the PCSX2 options".into());
    }
    if any {
        out.push(cur);
    }
    Ok(out)
}

impl LaunchOptions {
    /// Command-line options for PCSX2, or an error naming a forbidden option.
    pub fn to_args(&self) -> Result<Vec<OsString>, String> {
        let mut args: Vec<OsString> = Vec::new();
        for (on, flag) in [(self.fullscreen, "-fullscreen"), (self.fastboot, "-fastboot"), (self.bigpicture, "-bigpicture")] {
            if on {
                args.push(flag.into());
            }
        }
        for a in split_args(&self.extra)? {
            let lower = a.to_ascii_lowercase();
            if FORBIDDEN_OPTIONS.contains(&lower.as_str()) {
                return Err(format!("forbidden_option: {a}"));
            }
            args.push(a.into());
        }
        Ok(args)
    }

    pub fn load(st: &State) -> Result<Self, String> {
        match st.db.setting(SETTING_LAUNCH_OPTIONS).map_err(|e| e.to_string())? {
            None => Ok(Self::default()),
            Some(j) => serde_json::from_str(&j).map_err(|e| format!("stored PCSX2 start options are invalid: {e}")),
        }
    }

    /// Checks and stores the options.
    pub fn store(&self, st: &State) -> Result<(), String> {
        self.to_args()?;
        let j = serde_json::to_string(self).map_err(|e| e.to_string())?;
        st.db.set_setting(SETTING_LAUNCH_OPTIONS, &j).map_err(|e| e.to_string())
    }
}

/// Progress of a session, for front ends.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "step")]
pub enum SessionStep {
    BackingUp,
    Started { command: String },
    Exited { code: Option<i32> },
    WaitingForOtherPcsx2,
    BackingUpAfter,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionReport {
    pub recovered: Vec<RecoveryAction>,
    pub before: Vec<SnapLine>,
    pub exit_code: Option<i32>,
    pub after: Vec<SnapLine>,
    /// Units with a new version after the session.
    pub changed: usize,
    /// The post-session backup did not run because another PCSX2 instance kept running.
    pub after_skipped: bool,
    pub after_failed: bool,
}

/// Runs one guarded PCSX2 session. Refuses to start PCSX2 if anything could be lost: open restore
/// journal entries, blocking findings (e.g. crash leftovers PCSX2 would overwrite), or a failed
/// pre-launch backup.
pub fn run_session(
    st: &mut State,
    adapter: &Pcsx2Adapter,
    exe: &Path,
    game: Option<&Path>,
    extra: &[OsString],
    mut on_step: impl FnMut(&SessionStep),
) -> Result<SessionReport, String> {
    if let Some(g) = game {
        if !g.is_file() {
            return Err(format!("game image not found: {}", g.display()));
        }
    }
    if !exe.is_file() {
        return Err(format!("PCSX2 not found: {}", exe.display()));
    }
    let pargs = rgs_pcsx2::launch::launch_args(&adapter.paths, game, extra)?;
    let pid = profile_id(st, adapter)?;
    let _lock = lock_and_gate(st, pid, "launch session")?;
    let recovered = run_recovery(st)?;
    let open = st.db.journal_open().map_err(|e| e.to_string())?;
    if !open.is_empty() {
        return Err(format!("{} interrupted restore(s) need attention (see `rgs recover`); not starting PCSX2", open.len()));
    }

    on_step(&SessionStep::BackingUp);
    let report = adapter.scan();
    // Back up first (this also secures crash leftovers as recovery versions, plan §4.5), then decide.
    let before = snapshot_all(st, pid, &report, "before launch");
    if report.discovery.has_blocking_findings() {
        let msgs: Vec<_> = report.discovery.findings.iter().filter(|f| f.severity == rgs_adapter_api::Severity::Error).map(|f| f.message.clone()).collect();
        return Err(format!("not starting PCSX2: {}", msgs.join("; ")));
    }
    if before.iter().any(|l| l.error.is_some()) {
        return Err("not starting PCSX2: the pre-launch backup failed for some saves".into());
    }

    let command = format!("{} {}", exe.display(), pargs.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" "));
    on_step(&SessionStep::Started { command });
    let status = std::process::Command::new(exe).args(&pargs).status().map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    let exit_code = status.code();
    on_step(&SessionStep::Exited { code: exit_code });

    // Process exit = cards closed and flushed (Phase 0 [R]). Make sure no other instance is still running.
    let mut waited = 0;
    while check_quiescent(&Probe).is_err() {
        if waited == 0 {
            on_step(&SessionStep::WaitingForOtherPcsx2);
        }
        if waited >= 30 {
            return Ok(SessionReport { recovered, before, exit_code, after: Vec::new(), changed: 0, after_skipped: true, after_failed: false });
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        waited += 1;
    }
    on_step(&SessionStep::BackingUpAfter);
    let report = adapter.scan();
    let after = snapshot_all(st, pid, &report, "after session");
    let changed = after.iter().filter(|l| matches!(l.outcome, Some(SnapshotOutcome::Created { .. }))).count();
    let after_failed = after.iter().any(|l| l.error.is_some()) || report.discovery.has_blocking_findings();
    Ok(SessionReport { recovered, before, exit_code, after, changed, after_skipped: false, after_failed })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &Path, serial: &str, title: &str, ty: u8) -> GameEntry {
        GameEntry { path: path.to_path_buf(), serial: serial.into(), title: title.into(), entry_type: ty, crc: 0 }
    }

    #[test]
    fn launch_options_to_args() {
        let o = LaunchOptions { fullscreen: true, fastboot: false, bigpicture: true, extra: r#"-logfile "C:\my logs\p.log"  -turbo"#.into() };
        let a: Vec<String> = o.to_args().unwrap().into_iter().map(|s| s.into_string().unwrap()).collect();
        assert_eq!(a, ["-fullscreen", "-bigpicture", "-logfile", r"C:\my logs\p.log", "-turbo"]);
        assert_eq!(LaunchOptions::default().to_args().unwrap().len(), 0);
        for bad in ["-datapath C:\\x", "-PORTABLE", "-- game.iso", "-elf x.elf", "-state 1"] {
            let e = LaunchOptions { extra: bad.into(), ..Default::default() }.to_args().unwrap_err();
            assert!(e.starts_with("forbidden_option"), "{bad}: {e}");
        }
        assert!(LaunchOptions { extra: "\"open".into(), ..Default::default() }.to_args().is_err());
        // Old/partial JSON still loads (serde default).
        let o: LaunchOptions = serde_json::from_str(r#"{"fullscreen":true}"#).unwrap();
        assert!(o.fullscreen && o.extra.is_empty());
    }

    #[test]
    fn games_one_per_serial_chosen_wins_missing_files_skipped() {
        let dir = std::env::temp_dir().join(format!("rgs-games-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = |n: &str| {
            let p = dir.join(n);
            std::fs::write(&p, b"x").unwrap();
            p
        };
        let (a1, a2, b, mine) = (f("a1.chd"), f("a2.chd"), f("b.iso"), f("mine.iso"));
        let list = vec![
            entry(&a1, "SLES-1", "Alpha", 0),
            entry(&a2, "sles-1", "Alpha", 0),
            entry(&b, "SLUS-2", "Beta", 0),
            entry(&dir.join("gone.iso"), "SLUS-3", "Gone", 0),
            entry(&dir.join("x.elf"), "", "Homebrew", 2),
        ];
        let mut chosen = HashMap::new();
        chosen.insert("SLUS-2".to_string(), mine.clone());
        chosen.insert("SCES-4".to_string(), f("only-chosen.iso"));
        chosen.insert("SCES-5".to_string(), dir.join("chosen-but-deleted.iso"));
        let idx = GameIndex { chosen, list, status: GameListStatus::Loaded(5) };
        let g = idx.games();
        let got: Vec<_> = g.iter().map(|g| (g.serial.as_str(), g.path.file_name().unwrap().to_string_lossy().into_owned())).collect();
        assert_eq!(got, vec![("SLES-1", "a1.chd".into()), ("SLUS-2", "mine.iso".into()), ("SCES-4", "only-chosen.iso".into())]);
        assert!(matches!(g[1].source, GameSource::Chosen));
        assert_eq!(idx.resolve("sles-1").unwrap().alternatives, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
