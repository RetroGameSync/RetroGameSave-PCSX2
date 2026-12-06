// SPDX-License-Identifier: AGPL-3.0-or-later
//! RetroGameSync desktop app (ADR-0004): view PS2 saves, back them up, restore stored versions,
//! and start the matching game in a guarded PCSX2 session.
//!
//! Every command is a thin wrapper around `rgs-app`, the same service layer the CLI uses — the GUI
//! has no write path of its own. Usage: `retrogamesync [--data-root <dir> | --datapath <dir>]
//! [--exe-dir <dir>] [--state <dir>] [--pcsx2 <exe>]` (same meaning as for `rgs`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rgs_app::launch::{run_session, GameIndex, SessionReport, SessionStep, SETTING_PCSX2_EXE};
use rgs_app::overview::Overview;
use rgs_app::rgs_pcsx2::config::LocateOptions;
use rgs_app::rgs_pcsx2::Pcsx2Adapter;
use rgs_app::{RestorePlan, SnapLine, State};
use rgs_core::restore::{RecoveryAction, RestoreOutcome};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

struct Ctx {
    opts: LocateOptions,
    state_dir: Option<PathBuf>,
    pcsx2_exe: Option<PathBuf>,
    /// The running launcher session, if any (one at a time).
    session: Mutex<Option<SessionView>>,
}

impl Ctx {
    /// Opens state and locates PCSX2 fresh for every command (cheap; picks up config changes).
    fn with<T>(&self, f: impl FnOnce(&mut State, &Pcsx2Adapter) -> Result<T, String>) -> Result<T, String> {
        let adapter = rgs_app::locate(&self.opts)?;
        let mut st = rgs_app::open_state(self.state_dir.clone())?;
        f(&mut st, &adapter)
    }
}

#[tauri::command(async)]
fn overview(ctx: tauri::State<'_, Ctx>) -> Result<Overview, String> {
    ctx.with(|st, a| rgs_app::overview::overview(st, a, ctx.pcsx2_exe.as_deref()))
}

#[derive(Serialize)]
struct BackupResult {
    lines: Vec<SnapLine>,
    created: usize,
    failed: usize,
}

#[tauri::command(async)]
fn backup_now(ctx: tauri::State<'_, Ctx>) -> Result<BackupResult, String> {
    ctx.with(|st, a| {
        let (lines, _) = rgs_app::backup_now(st, a, "manual (app)")?;
        let created = lines.iter().filter(|l| matches!(l.outcome, Some(rgs_core::snapshot::SnapshotOutcome::Created { .. }))).count();
        let failed = lines.iter().filter(|l| l.error.is_some()).count();
        Ok(BackupResult { lines, created, failed })
    })
}

#[tauri::command(async)]
fn plan_restore(ctx: tauri::State<'_, Ctx>, snapshot_id: i64) -> Result<RestorePlan, String> {
    ctx.with(|st, a| rgs_app::plan_restore(st, a, snapshot_id).map(|(p, _)| p))
}

#[derive(Serialize)]
struct RestoreResult {
    outcome: RestoreOutcome,
    recovered: Vec<RecoveryAction>,
}

#[tauri::command(async)]
fn restore(ctx: tauri::State<'_, Ctx>, snapshot_id: i64) -> Result<RestoreResult, String> {
    ctx.with(|st, a| rgs_app::execute_restore(st, a, snapshot_id).map(|(outcome, recovered)| RestoreResult { outcome, recovered }))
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
    ctx.with(|st, a| {
        let pid = rgs_app::profile_id(st, a)?;
        st.db.set_game_file(pid, &serial, &path.to_string_lossy()).map_err(|e| e.to_string())
    })?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Forgets the user's choice; PCSX2's game list is used again.
#[tauri::command(async)]
fn clear_game(ctx: tauri::State<'_, Ctx>, serial: String) -> Result<(), String> {
    ctx.with(|st, a| {
        let pid = rgs_app::profile_id(st, a)?;
        st.db.clear_game_file(pid, &serial).map_err(|e| e.to_string())
    })
}

#[tauri::command(async)]
fn choose_pcsx2(app: AppHandle, ctx: tauri::State<'_, Ctx>) -> Result<Option<String>, String> {
    let mut dialog = app.dialog().file().set_title("PCSX2-Programm auswählen");
    if cfg!(windows) {
        dialog = dialog.add_filter("Programm", &["exe"]);
    }
    let Some(file) = dialog.blocking_pick_file() else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    ctx.with(|st, _| st.db.set_setting(SETTING_PCSX2_EXE, &path.to_string_lossy()).map_err(|e| e.to_string()))?;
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
    let (game, exe) = ctx.with(|st, a| {
        let game = GameIndex::load(st, a)?.resolve(&serial).ok_or(format!("no game image known for {serial}"))?;
        let exe = rgs_app::launch::pcsx2_exe(st, ctx.pcsx2_exe.as_deref()).ok_or("PCSX2 not found")?;
        Ok((game, exe))
    })?;
    let view = SessionView { serial, game: game.path.to_string_lossy().into_owned(), title: game.title.clone(), step: SessionStep::BackingUp };
    {
        let mut slot = ctx.session.lock().unwrap();
        if slot.is_some() {
            return Err("a game session is already running".into());
        }
        *slot = Some(view.clone());
    }
    std::thread::spawn(move || {
        let ctx = app.state::<Ctx>();
        let set_step = |step: &SessionStep| {
            let mut s = ctx.session.lock().unwrap();
            if let Some(v) = s.as_mut() {
                v.step = step.clone();
                let _ = app.emit("session", SessionEvent::Step { session: v.clone() });
            }
        };
        let result = ctx.with(|st, a| run_session(st, a, &exe, Some(&game.path), &[], set_step));
        let session = ctx.session.lock().unwrap().take().unwrap_or(view);
        let _ = match result {
            Ok(report) => app.emit("session", SessionEvent::Finished { session, report }),
            Err(error) => app.emit("session", SessionEvent::Failed { session, error }),
        };
    });
    Ok(())
}

fn parse_args() -> Result<Ctx, String> {
    let mut ctx = Ctx { opts: LocateOptions::default(), state_dir: None, pcsx2_exe: None, session: Mutex::new(None) };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().map(PathBuf::from).ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--data-root" => ctx.opts.data_root = Some(value("--data-root")?),
            "--datapath" => ctx.opts.datapath_arg = Some(value("--datapath")?),
            "--exe-dir" => ctx.opts.exe_dir = Some(value("--exe-dir")?),
            "--state" => ctx.state_dir = Some(value("--state")?),
            "--pcsx2" => ctx.pcsx2_exe = Some(value("--pcsx2")?),
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    if ctx.opts.data_root.is_some() && ctx.opts.datapath_arg.is_some() {
        return Err("use either --data-root or --datapath, not both".into());
    }
    Ok(ctx)
}

fn main() {
    let ctx = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("retrogamesync: {e}");
            std::process::exit(1);
        }
    };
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
            play
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the RetroGameSync window");
}
