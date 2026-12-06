// SPDX-License-Identifier: AGPL-3.0-or-later
//! RetroGameSync desktop app (ADR-0004, ADR-0005): view PS2 saves, back them up, restore stored
//! versions, and start the matching game in a guarded PCSX2 session.
//!
//! Every command is a thin wrapper around `rgs-app`, the same service layer the CLI uses — the GUI
//! has no write path of its own. On first start the user confirms which PCSX2 data folder to use;
//! nothing is read beyond existence checks and nothing is written before that.
//!
//! Usage: `retrogamesync [--data-root <dir> | --datapath <dir>] [--exe-dir <dir>] [--state <dir>]
//! [--pcsx2 <exe>] [--default-data-root <dir>]`. The location options fix the PCSX2 folder (as for
//! `rgs`) and skip the setup; `--default-data-root` replaces PCSX2's standard folder in the setup
//! (tests on isolated profiles only).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod log;

use log::Log;
use rgs_app::launch::{run_session, GameIndex, LaunchOptions, SessionReport, SessionStep, SETTING_PCSX2_EXE};
use rgs_app::overview::Overview;
use rgs_app::rgs_pcsx2::config::LocateOptions;
use rgs_app::rgs_pcsx2::Pcsx2Adapter;
use rgs_app::setup::{self, Candidate, RootChoice};
use rgs_app::{RestorePlan, SnapLine, State};
use rgs_core::restore::{RecoveryAction, RestoreOutcome};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

/// Error code the UI answers with the setup screen.
const SETUP_REQUIRED: &str = "setup_required";
/// Where testers get the source code (AGPL, ADR-0005 item 8).
const SOURCE_URL: Option<&str> = Some("https://github.com/RetroGameSync/RetroGameSave-PCSX2");
const LICENSE_TEXT: &str = include_str!("../../../LICENSE");
const THIRD_PARTY_NOTICES: &str = include_str!("../licenses/THIRD-PARTY-NOTICES.txt");

struct Ctx {
    /// PCSX2 folder fixed on the command line; overrides the stored choice.
    cli_opts: Option<LocateOptions>,
    /// Replaces PCSX2's standard folder for the "default" choice (tests only).
    default_override: Option<PathBuf>,
    state_dir: Option<PathBuf>,
    pcsx2_exe: Option<PathBuf>,
    log: Log,
    /// The running launcher session, if any (one at a time).
    session: Mutex<Option<SessionView>>,
}

impl Ctx {
    fn locate_opts(&self, st: &State) -> Result<LocateOptions, String> {
        if let Some(o) = &self.cli_opts {
            return Ok(o.clone());
        }
        match setup::stored_choice(st)? {
            Some(c) => Ok(setup::options_for(&c, self.default_override.as_deref())),
            None => Err(SETUP_REQUIRED.into()),
        }
    }

    /// Opens state and locates PCSX2 fresh for every command (cheap; picks up config changes).
    fn with<T>(&self, f: impl FnOnce(&mut State, &Pcsx2Adapter) -> Result<T, String>) -> Result<T, String> {
        let mut st = rgs_app::open_state(self.state_dir.clone())?;
        let opts = self.locate_opts(&st)?;
        let adapter = rgs_app::locate(&opts)?;
        f(&mut st, &adapter)
    }

    /// Logs a failed command (except the expected "setup required").
    fn logged<T>(&self, action: &str, r: Result<T, String>) -> Result<T, String> {
        if let Err(e) = &r {
            if e != SETUP_REQUIRED {
                self.log.error(format!("{action}: {e}"));
            }
        }
        r
    }

    fn session_running(&self) -> bool {
        self.session.lock().unwrap().is_some()
    }
}

#[tauri::command(async)]
fn overview(ctx: tauri::State<'_, Ctx>) -> Result<Overview, String> {
    ctx.logged("overview", ctx.with(|st, a| rgs_app::overview::overview(st, a, ctx.pcsx2_exe.as_deref())))
}

#[derive(Serialize)]
struct BackupResult {
    lines: Vec<SnapLine>,
    created: usize,
    failed: usize,
}

#[tauri::command(async)]
fn backup_now(ctx: tauri::State<'_, Ctx>) -> Result<BackupResult, String> {
    let r = ctx.with(|st, a| {
        let (lines, _) = rgs_app::backup_now(st, a, "manual (app)")?;
        let created = lines.iter().filter(|l| matches!(l.outcome, Some(rgs_core::snapshot::SnapshotOutcome::Created { .. }))).count();
        let failed = lines.iter().filter(|l| l.error.is_some()).count();
        for l in lines.iter().filter(|l| l.error.is_some()) {
            ctx.log.error(format!("backup {} :: {}: {}", l.card_id, l.unit_key, l.error.as_deref().unwrap_or_default()));
        }
        Ok(BackupResult { lines, created, failed })
    });
    if let Ok(b) = &r {
        ctx.log.info(format!("backup: {} new version(s), {} failed", b.created, b.failed));
    }
    ctx.logged("backup", r)
}

#[tauri::command(async)]
fn plan_restore(ctx: tauri::State<'_, Ctx>, snapshot_id: i64) -> Result<RestorePlan, String> {
    ctx.logged("plan restore", ctx.with(|st, a| rgs_app::plan_restore(st, a, snapshot_id).map(|(p, _)| p)))
}

#[derive(Serialize)]
struct RestoreResult {
    outcome: RestoreOutcome,
    recovered: Vec<RecoveryAction>,
}

#[tauri::command(async)]
fn restore(ctx: tauri::State<'_, Ctx>, snapshot_id: i64) -> Result<RestoreResult, String> {
    let r = ctx.with(|st, a| rgs_app::execute_restore(st, a, snapshot_id).map(|(outcome, recovered)| RestoreResult { outcome, recovered }));
    if let Ok(res) = &r {
        ctx.log.info(format!("restore of version #{snapshot_id}: {:?}", res.outcome));
    }
    ctx.logged(&format!("restore of version #{snapshot_id}"), r)
}

// ---------------------------------------------------------------- launcher

const GAME_EXTENSIONS: &[&str] = &["iso", "chd", "cso", "zso", "gz", "bin", "img", "mdf", "nrg", "elf"];

/// Lets the user pick the game image for `serial`; stores only the path. `None` if cancelled.
#[tauri::command(async)]
fn choose_game(app: AppHandle, ctx: tauri::State<'_, Ctx>, serial: String) -> Result<Option<String>, String> {
    let Some(file) = app.dialog().file().set_title(format!("Spiel für {serial} auswählen")).add_filter("PS2-Spiele", GAME_EXTENSIONS).blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let r = ctx.with(|st, a| {
        let pid = rgs_app::profile_id(st, a)?;
        st.db.set_game_file(pid, &serial, &path.to_string_lossy()).map_err(|e| e.to_string())
    });
    ctx.logged("choose game", r)?;
    ctx.log.info(format!("game for {serial}: {}", path.display()));
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Forgets the user's choice; PCSX2's game list is used again.
#[tauri::command(async)]
fn clear_game(ctx: tauri::State<'_, Ctx>, serial: String) -> Result<(), String> {
    let r = ctx.with(|st, a| {
        let pid = rgs_app::profile_id(st, a)?;
        st.db.clear_game_file(pid, &serial).map_err(|e| e.to_string())
    });
    ctx.logged("clear game", r)
}

#[tauri::command(async)]
fn choose_pcsx2(app: AppHandle, ctx: tauri::State<'_, Ctx>) -> Result<Option<String>, String> {
    let mut dialog = app.dialog().file().set_title("PCSX2-Programm auswählen");
    if cfg!(windows) {
        dialog = dialog.add_filter("Programm", &["exe"]);
    }
    let Some(file) = dialog.blocking_pick_file() else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let st = rgs_app::open_state(ctx.state_dir.clone())?;
    ctx.logged("choose PCSX2", st.db.set_setting(SETTING_PCSX2_EXE, &path.to_string_lossy()).map_err(|e| e.to_string()))?;
    ctx.log.info(format!("PCSX2 program: {}", path.display()));
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[derive(Debug, Clone, Serialize)]
struct SessionView {
    serial: String,
    game: String,
    title: Option<String>,
    step: SessionStep,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SessionEvent {
    Step { session: SessionView },
    Finished { session: SessionView, report: SessionReport },
    Failed { session: SessionView, error: String },
}

#[tauri::command]
fn session_state(ctx: tauri::State<'_, Ctx>) -> Option<SessionView> {
    ctx.session.lock().unwrap().clone()
}

/// Starts the game for `serial` in a guarded session. Returns once the session thread runs;
/// progress arrives as `session` events.
#[tauri::command(async)]
fn play(app: AppHandle, ctx: tauri::State<'_, Ctx>, serial: String) -> Result<(), String> {
    let (game, exe, args) = ctx.logged(
        "play",
        ctx.with(|st, a| {
            let game = GameIndex::load(st, a)?.resolve(&serial).ok_or(format!("no game image known for {serial}"))?;
            let exe = rgs_app::launch::pcsx2_exe(st, ctx.pcsx2_exe.as_deref()).ok_or("PCSX2 not found")?;
            let args = LaunchOptions::load(st)?.to_args()?;
            Ok((game, exe, args))
        }),
    )?;
    let view = SessionView { serial: serial.clone(), game: game.path.to_string_lossy().into_owned(), title: game.title.clone(), step: SessionStep::BackingUp };
    {
        let mut slot = ctx.session.lock().unwrap();
        if slot.is_some() {
            return Err("a game session is already running".into());
        }
        *slot = Some(view.clone());
    }
    ctx.log.info(format!("session for {serial}: {} with {} {:?}", game.path.display(), exe.display(), args));
    std::thread::spawn(move || {
        let ctx = app.state::<Ctx>();
        let set_step = |step: &SessionStep| {
            ctx.log.info(format!("session step: {step:?}"));
            let mut s = ctx.session.lock().unwrap();
            if let Some(v) = s.as_mut() {
                v.step = step.clone();
                let _ = app.emit("session", SessionEvent::Step { session: v.clone() });
            }
        };
        let result = ctx.with(|st, a| run_session(st, a, &exe, Some(&game.path), &args, set_step));
        let session = ctx.session.lock().unwrap().take().unwrap_or(view);
        let _ = match result {
            Ok(report) => {
                ctx.log.info(format!(
                    "session finished: exit code {:?}, {} changed, after_skipped {}, after_failed {}",
                    report.exit_code, report.changed, report.after_skipped, report.after_failed
                ));
                app.emit("session", SessionEvent::Finished { session, report })
            }
            Err(error) => {
                ctx.log.error(format!("session failed: {error}"));
                app.emit("session", SessionEvent::Failed { session, error })
            }
        };
    });
    Ok(())
}

// ---------------------------------------------------------------- setup, settings, about

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    /// No PCSX2 folder confirmed yet: show the setup screen.
    setup_required: bool,
    /// The PCSX2 folder is fixed by command-line options (cannot be changed in the app).
    location_fixed: bool,
    choice: Option<RootChoice>,
    state_dir: Option<PathBuf>,
    log_file: Option<PathBuf>,
    /// Bytes used by stored versions.
    store_bytes: u64,
    source_url: Option<&'static str>,
    launch_options: LaunchOptions,
}

fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

#[tauri::command(async)]
fn app_info(ctx: tauri::State<'_, Ctx>) -> Result<AppInfo, String> {
    let st = ctx.logged("open state", rgs_app::open_state(ctx.state_dir.clone()))?;
    let choice = setup::stored_choice(&st)?;
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        setup_required: ctx.cli_opts.is_none() && choice.is_none(),
        location_fixed: ctx.cli_opts.is_some(),
        choice,
        store_bytes: dir_size(&st.dir.join("store")),
        state_dir: Some(st.dir.clone()),
        log_file: ctx.log.path().cloned(),
        source_url: SOURCE_URL,
        launch_options: LaunchOptions::load(&st).unwrap_or_default(),
    })
}

/// Stores the PCSX2 start options (checked first: no options that bypass the guarded session).
#[tauri::command(async)]
fn set_launch_options(ctx: tauri::State<'_, Ctx>, options: LaunchOptions) -> Result<(), String> {
    let st = rgs_app::open_state(ctx.state_dir.clone())?;
    options.store(&st)?;
    ctx.log.info(format!("PCSX2 start options: {:?}", options.to_args().unwrap_or_default()));
    Ok(())
}

/// Folders the setup screen offers (read-only checks).
#[tauri::command(async)]
fn setup_candidates(ctx: tauri::State<'_, Ctx>) -> Result<Vec<Candidate>, String> {
    let st = rgs_app::open_state(ctx.state_dir.clone())?;
    let exe = rgs_app::launch::pcsx2_exe(&st, ctx.pcsx2_exe.as_deref());
    Ok(setup::candidates(ctx.default_override.as_deref(), exe.as_deref()))
}

/// Lets the user pick a folder; returns it as checked (`None` if cancelled).
#[tauri::command(async)]
fn pick_data_folder(app: AppHandle) -> Result<Option<Candidate>, String> {
    let Some(dir) = app.dialog().file().set_title("PCSX2-Datenordner auswählen").blocking_pick_folder() else { return Ok(None) };
    let dir = dir.into_path().map_err(|e| e.to_string())?;
    Ok(setup::check_picked(&dir))
}

/// Stores the PCSX2 folder to use (first-run setup or settings). Checks it again first.
#[tauri::command(async)]
fn set_location(ctx: tauri::State<'_, Ctx>, choice: RootChoice) -> Result<Candidate, String> {
    if ctx.cli_opts.is_some() {
        return Err("location_fixed".into());
    }
    if ctx.session_running() {
        return Err("a game session is already running".into());
    }
    let c = setup::check(choice.clone(), ctx.default_override.as_deref()).ok_or("could not determine the PCSX2 data folder")?;
    if !c.usable() {
        return Err(format!("not_a_pcsx2_folder: {}", c.data_root.display()));
    }
    let st = rgs_app::open_state(ctx.state_dir.clone())?;
    ctx.logged("set PCSX2 folder", setup::store_choice(&st, &choice))?;
    ctx.log.info(format!("PCSX2 data folder set: {:?} -> {}", choice, c.data_root.display()));
    Ok(c)
}

/// Opens the backup folder or the log file with the system's file manager / default app.
#[tauri::command(async)]
fn open_location(ctx: tauri::State<'_, Ctx>, what: String) -> Result<(), String> {
    let path = match what.as_str() {
        "backups" => rgs_app::open_state(ctx.state_dir.clone())?.dir,
        "log" => ctx.log.path().cloned().filter(|p| p.is_file()).ok_or("no_log_yet")?,
        _ => return Err(format!("unknown location '{what}'")),
    };
    #[cfg(windows)]
    let cmd = "explorer";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = "xdg-open";
    std::process::Command::new(cmd).arg(&path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn license_text() -> &'static str {
    LICENSE_TEXT
}

#[tauri::command]
fn third_party_notices() -> &'static str {
    THIRD_PARTY_NOTICES
}

fn parse_args() -> Result<Ctx, String> {
    let mut opts = LocateOptions::default();
    let (mut state_dir, mut pcsx2_exe, mut default_override) = (None, None, None);
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().map(PathBuf::from).ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--data-root" => opts.data_root = Some(value("--data-root")?),
            "--datapath" => opts.datapath_arg = Some(value("--datapath")?),
            "--exe-dir" => opts.exe_dir = Some(value("--exe-dir")?),
            "--state" => state_dir = Some(value("--state")?),
            "--pcsx2" => pcsx2_exe = Some(value("--pcsx2")?),
            "--default-data-root" => default_override = Some(value("--default-data-root")?),
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    if opts.data_root.is_some() && opts.datapath_arg.is_some() {
        return Err("use either --data-root or --datapath, not both".into());
    }
    let fixed = opts.data_root.is_some() || opts.datapath_arg.is_some() || opts.exe_dir.is_some();
    let log = Log::new(state_dir.clone().or_else(rgs_app::default_state_dir));
    Ok(Ctx { cli_opts: fixed.then_some(opts), default_override, state_dir, pcsx2_exe, log, session: Mutex::new(None) })
}

fn main() {
    let ctx = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("retrogamesync: {e}");
            std::process::exit(1);
        }
    };
    ctx.log.info(format!("RetroGameSync {} started", env!("CARGO_PKG_VERSION")));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(ctx)
        .invoke_handler(tauri::generate_handler![
            overview,
            backup_now,
            plan_restore,
            restore,
            choose_game,
            clear_game,
            choose_pcsx2,
            session_state,
            play,
            app_info,
            setup_candidates,
            pick_data_folder,
            set_location,
            open_location,
            set_launch_options,
            license_text,
            third_party_notices
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the RetroGameSync window");
}
