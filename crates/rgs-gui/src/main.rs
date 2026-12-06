// SPDX-License-Identifier: AGPL-3.0-or-later
//! RetroGameSync desktop app (ADR-0004): view PS2 saves, back them up, restore stored versions.
//!
//! Every command is a thin wrapper around `rgs-app`, the same service layer the CLI uses — the GUI
//! has no write path of its own. Usage: `retrogamesync [--data-root <dir> | --datapath <dir>]
//! [--exe-dir <dir>] [--state <dir>]` (same meaning as for `rgs`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rgs_app::overview::Overview;
use rgs_app::rgs_pcsx2::config::LocateOptions;
use rgs_app::rgs_pcsx2::Pcsx2Adapter;
use rgs_app::{RestorePlan, SnapLine, State};
use rgs_core::restore::{RecoveryAction, RestoreOutcome};
use serde::Serialize;
use std::path::PathBuf;

struct Ctx {
    opts: LocateOptions,
    state_dir: Option<PathBuf>,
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
    ctx.with(|st, a| rgs_app::overview::overview(st, a))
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

fn parse_args() -> Result<Ctx, String> {
    let mut ctx = Ctx { opts: LocateOptions::default(), state_dir: None };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().map(PathBuf::from).ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--data-root" => ctx.opts.data_root = Some(value("--data-root")?),
            "--datapath" => ctx.opts.datapath_arg = Some(value("--datapath")?),
            "--exe-dir" => ctx.opts.exe_dir = Some(value("--exe-dir")?),
            "--state" => ctx.state_dir = Some(value("--state")?),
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
        .manage(ctx)
        .invoke_handler(tauri::generate_handler![overview, backup_now, plan_restore, restore])
        .run(tauri::generate_context!())
        .expect("failed to start the RetroGameSync window");
}
