// SPDX-License-Identifier: AGPL-3.0-or-later
//! `rgs` — RetroGameSync command-line client.
//!
//! Phase 1 M3. None of these commands writes to PCSX2 data:
//! - `scan`     lists cards, slots, units and findings
//! - `status`   compares every unit with its latest local snapshot (content hashes only)
//! - `snapshot` copies new or changed units into the local snapshot store
//! - `history`  lists stored versions
//! - `verify`   re-hashes every stored version
//! - `server`   optional sync with a self-hosted RetroGameSync server (ADR-0006): pair, upload

use rgs_adapter_api::{SaveUnit, Severity, UnitKind};
use rgs_app::{checksum_only_change, lock_and_gate, profile_id, run_recovery, snapshot_all, Pcsx2Env, Probe, SnapLine, State};
use rgs_core::manifest::UnitManifest;
use rgs_core::restore::{export, restore, RecoveryAction, RestoreOutcome, RestoreRequest};
use rgs_core::session::ProcessProbe;
use rgs_core::session::{check_quiescent, WatchAction, Watcher};
use rgs_core::snapshot::{assess, snapshot_unit, verify_all, SnapshotOutcome, UnitStatus};
use rgs_core::time::format_utc;
use rgs_pcsx2::config::LocateOptions;
use rgs_pcsx2::Pcsx2Adapter;
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
rgs — RetroGameSync (Phase 1, local only)

USAGE:
    rgs scan     [LOCATION] [--hash] [--json]
    rgs status   [LOCATION] [--state <dir>] [--json]
    rgs snapshot [LOCATION] [--state <dir>] [--reason <text>] [--json]
    rgs saves    [LOCATION] [--state <dir>] [--json]
    rgs history  [LOCATION] [--state <dir>] [--json]
    rgs verify   [--state <dir>] [--json]
    rgs restore  --snapshot <id> [LOCATION] [--state <dir>] [--yes] [--json]
    rgs export   --snapshot <id> --to <path> [--state <dir>]
    rgs recover  [LOCATION] [--state <dir>]
    rgs launch   [LOCATION] [--state <dir>] [--pcsx2 <exe>] [--game <image>] [-- <PCSX2 options>]
    rgs watch    [LOCATION] [--state <dir>] [--interval <s>] [--settle <n>]
    rgs orphan   --card <name> (--convert | --discard) [LOCATION] [--state <dir>] [--yes]
    rgs server pair <url> [--name <device name>] [--state <dir>]
    rgs server status [--state <dir>] [--json]
    rgs server push [LOCATION] [--state <dir>] [--json]
    rgs server pull [LOCATION] [--state <dir>] [--yes]
    rgs server auto-pull (on | off) [--state <dir>]
    rgs server unpair [--state <dir>] [--yes]
    rgs --version

LOCATION (PCSX2 data folder; default: the OS default PCSX2 folder):
    --data-root <dir>   the folder containing inis/ and memcards/
    --datapath <dir>    same meaning as PCSX2's -datapath: uses <dir>/PCSX2
    --exe-dir <dir>     folder of pcsx2-qt.exe, used to detect portable mode

OTHER OPTIONS:
    --state <dir>       RetroGameSync state folder (snapshot store + state.db)
                        default: <local app data>/RetroGameSync
    --hash              scan: compute SHA-256 manifests for every unit
    --reason <text>     snapshot: note stored with each new version (default: manual)
    --snapshot <id>     restore/export: the stored version (see `rgs history`)
    --to <path>         export: new file or folder to create (never overwritten)
    --yes               restore: actually do it (without it, only the plan is shown)
    --pcsx2 <exe>       launch: PCSX2 executable (default: the usual install location)
    --game <image>      launch: boot this image; PCSX2 runs with -batch and exits with the game
    --interval <s>      watch: seconds between checks (default 5)
    --settle <n>        watch: quiet checks after PCSX2 exits before snapshotting (default 2)
    --card <name>       orphan: the card whose crash leftover (<name>x) to resolve
    --convert           orphan: make the leftover the card's new content (previous content kept)
    --discard           orphan: remove the leftover (it stays in the store as a version)
    --name <text>       server pair: how this device is listed in the dashboard
    --json              machine-readable output

SERVER SYNC (optional, ADR-0006):
    Without `rgs server pair` nothing is ever sent anywhere. Pairing shows a code here that
    you enter in the server's dashboard (Devices -> Pair). Once paired, `launch` and `watch`
    upload new versions after each backup; `server push` does it on demand. Uploads come from
    the local snapshot store. If the server has a different newer version, both are kept
    (open conflict in the dashboard); nothing is overwritten or merged.
    `server pull` takes over newer server versions of saves that did not change here: shows
    the plan, and with --yes downloads, verifies and restores them like `restore` (backup of
    the current save first, PCSX2 must be closed). With `server auto-pull on`, `launch` does
    this before starting PCSX2 (off by default).

Only `restore` and `recover` write PCSX2 data. They first back up the current local
version, replace a unit as a whole and verify it; they and `snapshot` refuse to run
while PCSX2 is running.

EXIT CODES:
    0  ok    1  usage or I/O error    2  blocking findings / unstable units / verification problems
";

#[derive(Default)]
struct Args {
    opts: LocateOptions,
    state: Option<PathBuf>,
    reason: Option<String>,
    pcsx2: Option<PathBuf>,
    game: Option<PathBuf>,
    extra: Vec<std::ffi::OsString>,
    interval: Option<u64>,
    settle: Option<u32>,
    iterations: Option<u64>,
    snapshot: Option<i64>,
    card: Option<String>,
    convert: bool,
    discard: bool,
    to: Option<PathBuf>,
    name: Option<String>,
    yes: bool,
    hash: bool,
    json: bool,
}

fn parse_args(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--data-root" => a.opts.data_root = Some(value("--data-root")?.into()),
            "--datapath" => a.opts.datapath_arg = Some(value("--datapath")?.into()),
            "--exe-dir" => a.opts.exe_dir = Some(value("--exe-dir")?.into()),
            "--state" => a.state = Some(value("--state")?.into()),
            "--reason" => a.reason = Some(value("--reason")?),
            "--snapshot" => a.snapshot = Some(value("--snapshot")?.parse().map_err(|_| "--snapshot needs a number".to_string())?),
            "--to" => a.to = Some(value("--to")?.into()),
            "--yes" => a.yes = true,
            "--name" => a.name = Some(value("--name")?),
            "--card" => a.card = Some(value("--card")?),
            "--convert" => a.convert = true,
            "--discard" => a.discard = true,
            "--pcsx2" => a.pcsx2 = Some(value("--pcsx2")?.into()),
            "--game" => a.game = Some(value("--game")?.into()),
            "--interval" => a.interval = Some(value("--interval")?.parse().map_err(|_| "--interval needs seconds".to_string())?),
            "--settle" => a.settle = Some(value("--settle")?.parse().map_err(|_| "--settle needs a number".to_string())?),
            "--iterations" => a.iterations = Some(value("--iterations")?.parse().map_err(|_| "--iterations needs a number".to_string())?),
            "--" => {
                a.extra.extend(it.by_ref().map(Into::into));
            }
            "--hash" => a.hash = true,
            "--json" => a.json = true,
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    if a.opts.data_root.is_some() && a.opts.datapath_arg.is_some() {
        return Err("use either --data-root or --datapath, not both".into());
    }
    Ok(a)
}

type CmdResult = Result<bool, String>; // Ok(blocking?)

fn print_json<T: Serialize>(v: &T) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(v).map_err(|e| e.to_string())?);
    Ok(())
}

fn locate(args: &Args) -> Result<Pcsx2Adapter, String> {
    rgs_app::locate(&args.opts)
}

fn open_state(args: &Args) -> Result<State, String> {
    rgs_app::open_state(args.state.clone())
}

fn unit_label(u: &SaveUnit) -> String {
    rgs_app::unit_label(&u.card_id, &u.unit_key)
}

// ---------------------------------------------------------------- scan

#[derive(Serialize)]
struct UnitOut<'a> {
    #[serde(flatten)]
    unit: &'a SaveUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    manifest: Option<UnitManifest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hash_error: Option<String>,
}

fn cmd_scan(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let report = adapter.scan();
    let units: Vec<UnitOut> = report
        .discovery
        .units
        .iter()
        .map(|u| {
            let (manifest, hash_error) = if args.hash {
                match UnitManifest::compute(u) {
                    Ok(m) => (Some(m), None),
                    Err(e) => (None, Some(e.to_string())),
                }
            } else {
                (None, None)
            };
            UnitOut { unit: u, manifest, hash_error }
        })
        .collect();
    let blocking = report.discovery.has_blocking_findings() || units.iter().any(|u| u.hash_error.is_some());

    if args.json {
        #[derive(Serialize)]
        struct Out<'a> {
            paths: &'a rgs_pcsx2::config::Pcsx2Paths,
            slots: &'a [rgs_pcsx2::config::SlotConfig],
            cards: &'a [rgs_pcsx2::discover::CardInfo],
            units: &'a [UnitOut<'a>],
            findings: &'a [rgs_adapter_api::Finding],
            blocking: bool,
        }
        print_json(&Out { paths: &adapter.paths, slots: &report.slots, cards: &report.cards, units: &units, findings: &report.discovery.findings, blocking })?;
        return Ok(blocking);
    }
    print_location(&adapter);
    println!("\nSlots:");
    for s in report.slots.iter().filter(|s| s.enabled) {
        println!("  {:<20} {}", s.label, s.filename);
    }
    println!("\nCards ({}):", report.cards.len());
    for c in &report.cards {
        let layout = c.layout.map(|l| format!(" {l:?}")).unwrap_or_default();
        let refs = if c.referenced_by.is_empty() { String::new() } else { format!("  <- {}", c.referenced_by.join(", ")) };
        println!("  {:<28} {:?}{}{}{}", c.card_id, c.kind, layout, if c.formatted { "" } else { " (unformatted)" }, refs);
    }
    println!("\nUnits ({}):", units.len());
    for u in &units {
        let size: u64 = u.unit.files.iter().map(|f| f.size).sum();
        let hint = u.unit.game_hint.as_deref().map(|g| format!(" [{g}]")).unwrap_or_default();
        println!("  {:<44} {:?}, {} file(s), {} bytes{}", unit_label(u.unit), u.unit.kind, u.unit.files.len(), size, hint);
        if let Some(m) = &u.manifest {
            println!("      sha256 {}", m.unit_hash);
        }
        if let Some(e) = &u.hash_error {
            println!("      HASH ERROR: {e}");
        }
    }
    print_findings(&report.discovery.findings);
    if blocking {
        println!("\nBLOCKING: resolve the errors above before syncing.");
    }
    Ok(blocking)
}

fn print_location(adapter: &Pcsx2Adapter) {
    let p = &adapter.paths;
    println!("PCSX2 data root : {} ({:?})", p.data_root.display(), p.source);
    println!("Settings        : {}{}", p.ini_path.display(), if p.ini_found { "" } else { "  [not found]" });
    println!("Memory cards    : {}", p.memcards_dir.display());
}

fn print_findings(f: &[rgs_adapter_api::Finding]) {
    if f.is_empty() {
        return;
    }
    println!("\nFindings ({}):", f.len());
    for sev in [Severity::Error, Severity::Warning, Severity::Info] {
        for x in f.iter().filter(|x| x.severity == sev) {
            println!("  {x}");
        }
    }
}

// ---------------------------------------------------------------- status

#[derive(Serialize)]
struct StatusLine {
    card_id: String,
    unit_key: String,
    kind: Option<UnitKind>,
    #[serde(flatten)]
    status: StatusOut,
    /// Raw images only: the change is limited to PCSX2's checksum at 0x210 (diagnostic).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    checksum_only: bool,
    head_snapshot: Option<i64>,
    head_created: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case", tag = "status", content = "detail")]
enum StatusOut {
    New,
    Unchanged,
    Changed,
    Unreadable(String),
    /// Known from earlier snapshots but no longer on disk. Its snapshots are kept.
    Missing,
}

fn cmd_status(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let st = open_state(args)?;
    let pid = profile_id(&st, &adapter)?;
    let report = adapter.scan();
    let mut lines = Vec::new();
    let mut seen = HashSet::new();
    let mut blocking = report.discovery.has_blocking_findings();
    for u in &report.discovery.units {
        seen.insert((u.card_id.clone(), u.unit_key.clone()));
        let a = assess(&st.db, pid, u).map_err(|e| e.to_string())?;
        let checksum_only = a.status == UnitStatus::Changed && a.head.as_ref().is_some_and(|h| checksum_only_change(&st, u, h.id));
        let status = match a.status {
            UnitStatus::New => StatusOut::New,
            UnitStatus::Unchanged => StatusOut::Unchanged,
            UnitStatus::Changed => StatusOut::Changed,
            UnitStatus::Unreadable(e) => {
                blocking = true;
                StatusOut::Unreadable(e)
            }
        };
        lines.push(StatusLine {
            card_id: u.card_id.clone(),
            unit_key: u.unit_key.clone(),
            kind: Some(u.kind),
            status,
            checksum_only,
            head_snapshot: a.head.as_ref().map(|h| h.id),
            head_created: a.head.as_ref().map(|h| format_utc(h.created_at)),
        });
    }
    for r in st.db.units(pid).map_err(|e| e.to_string())? {
        if !seen.contains(&(r.card_id.clone(), r.unit_key.clone())) && r.head_snapshot.is_some() {
            let head = st.db.head(r.id).map_err(|e| e.to_string())?;
            lines.push(StatusLine {
                card_id: r.card_id,
                unit_key: r.unit_key,
                kind: None,
                status: StatusOut::Missing,
                checksum_only: false,
                head_snapshot: head.as_ref().map(|h| h.id),
                head_created: head.as_ref().map(|h| format_utc(h.created_at)),
            });
        }
    }
    if args.json {
        #[derive(Serialize)]
        struct Out<'a> {
            data_root: &'a std::path::Path,
            state_dir: &'a std::path::Path,
            units: &'a [StatusLine],
            findings: &'a [rgs_adapter_api::Finding],
            blocking: bool,
        }
        print_json(&Out { data_root: &adapter.paths.data_root, state_dir: &st.dir, units: &lines, findings: &report.discovery.findings, blocking })?;
        return Ok(blocking);
    }
    print_location(&adapter);
    println!("State folder    : {}", st.dir.display());
    println!();
    for l in &lines {
        let label = if l.card_id == l.unit_key { l.card_id.clone() } else { format!("{} :: {}", l.card_id, l.unit_key) };
        let s = match &l.status {
            StatusOut::New => "NEW        (no snapshot yet)".to_string(),
            StatusOut::Unchanged => "unchanged".to_string(),
            StatusOut::Changed if l.checksum_only => "CHANGED    (only PCSX2 checksum at 0x210)".to_string(),
            StatusOut::Changed => "CHANGED   ".to_string(),
            StatusOut::Unreadable(e) => format!("UNREADABLE {e}"),
            StatusOut::Missing => "MISSING    (not on disk; stored versions kept)".to_string(),
        };
        let head = match (&l.head_snapshot, &l.head_created) {
            (Some(id), Some(t)) => format!("  [last snapshot #{id} {t}]"),
            _ => String::new(),
        };
        println!("  {label:<44} {s}{head}");
    }
    print_findings(&report.discovery.findings);
    Ok(blocking)
}

// ---------------------------------------------------------------- snapshot

fn print_snap_lines(lines: &[SnapLine], only_changes: bool) {
    for l in lines {
        let label = if l.card_id == l.unit_key { l.card_id.clone() } else { format!("{} :: {}", l.card_id, l.unit_key) };
        match (&l.outcome, &l.error) {
            (Some(SnapshotOutcome::Created { snapshot_id, unit_hash }), _) => println!("  {label:<44} saved as #{snapshot_id} ({})", &unit_hash.as_str()[..12]),
            (Some(SnapshotOutcome::AlreadyCurrent { snapshot_id }), _) if !only_changes => println!("  {label:<44} unchanged (#{snapshot_id})"),
            (_, Some(e)) => println!("  {label:<44} FAILED: {e}"),
            _ => {}
        }
    }
}

fn cmd_snapshot(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let mut st = open_state(args)?;
    let pid = profile_id(&st, &adapter)?;
    let _lock = lock_and_gate(&st, pid, "snapshot")?;
    let report = adapter.scan();
    let reason = args.reason.clone().unwrap_or_else(|| "manual".into());
    let lines = snapshot_all(&mut st, pid, &report, &reason);
    let failed = lines.iter().any(|l| l.error.is_some());
    let blocking = failed || report.discovery.has_blocking_findings();
    if args.json {
        #[derive(Serialize)]
        struct Out<'a> {
            units: &'a [SnapLine],
            findings: &'a [rgs_adapter_api::Finding],
            blocking: bool,
        }
        print_json(&Out { units: &lines, findings: &report.discovery.findings, blocking })?;
        return Ok(blocking);
    }
    println!("State folder: {}\n", st.dir.display());
    print_snap_lines(&lines, false);
    print_findings(&report.discovery.findings);
    if failed {
        println!("\nSome units could not be saved; nothing was recorded for them. Their previous versions are unaffected.");
    }
    Ok(blocking)
}

// ---------------------------------------------------------------- history

fn cmd_history(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let st = open_state(args)?;
    let pid = profile_id(&st, &adapter)?;
    #[derive(Serialize)]
    struct UnitHist {
        card_id: String,
        unit_key: String,
        kind: String,
        game_hint: Option<String>,
        snapshots: Vec<rgs_core::db::SnapshotRow>,
    }
    let mut out = Vec::new();
    for r in st.db.units(pid).map_err(|e| e.to_string())? {
        let snaps = st.db.snapshots(r.id).map_err(|e| e.to_string())?;
        if !snaps.is_empty() {
            out.push(UnitHist { card_id: r.card_id, unit_key: r.unit_key, kind: r.kind, game_hint: r.game_hint, snapshots: snaps });
        }
    }
    if args.json {
        print_json(&out)?;
        return Ok(false);
    }
    print_location(&adapter);
    if out.is_empty() {
        println!("\nNo snapshots yet.");
    }
    for u in &out {
        let label = if u.card_id == u.unit_key { u.card_id.clone() } else { format!("{} :: {}", u.card_id, u.unit_key) };
        let hint = u.game_hint.as_deref().map(|g| format!(" [{g}]")).unwrap_or_default();
        println!("\n{label} ({}){hint}", u.kind);
        for s in &u.snapshots {
            println!(
                "  #{:<5} {}  {}  {:>9} bytes  {} file(s)  {}",
                s.id,
                format_utc(s.created_at),
                &s.unit_hash.as_str()[..12],
                s.total_size,
                s.file_count,
                s.reason
            );
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------- verify

fn cmd_verify(args: &Args) -> CmdResult {
    let st = open_state(args)?;
    let (snaps, blobs, problems) = verify_all(&st.db, &st.store).map_err(|e| e.to_string())?;
    if args.json {
        #[derive(Serialize)]
        struct Out<'a> {
            snapshots: usize,
            blobs: usize,
            problems: &'a [rgs_core::snapshot::VerifyProblem],
        }
        print_json(&Out { snapshots: snaps, blobs, problems: &problems })?;
    } else {
        println!("State folder: {}", st.dir.display());
        println!("Checked {snaps} snapshot(s), {blobs} blob(s): {}", if problems.is_empty() { "all OK" } else { "PROBLEMS FOUND" });
        for p in &problems {
            println!("  #{} {}: {}", p.snapshot_id, p.rel_path.as_deref().unwrap_or("-"), p.problem);
        }
    }
    Ok(!problems.is_empty())
}

// ---------------------------------------------------------------- restore / export / recover

fn print_recovery(actions: &[RecoveryAction]) {
    for a in actions {
        println!("Recovered interrupted restore #{}: {}", a.journal_id, a.action);
    }
}

fn cmd_recover(args: &Args) -> CmdResult {
    let mut st = open_state(args)?;
    let adapter = locate(args)?;
    let pid = profile_id(&st, &adapter)?;
    let _lock = lock_and_gate(&st, pid, "recover")?;
    let actions = run_recovery(&mut st)?;
    if actions.is_empty() {
        println!("No interrupted restores.");
    }
    print_recovery(&actions);
    let open = st.db.journal_open().map_err(|e| e.to_string())?;
    for j in &open {
        println!("NEEDS ATTENTION: restore #{} -> {}: {} (staging: {})", j.id, j.target, j.detail, j.staging);
    }
    Ok(!open.is_empty())
}

fn cmd_restore(args: &Args) -> CmdResult {
    let snapshot_id = args.snapshot.ok_or("restore needs --snapshot <id> (see `rgs history`)")?;
    let adapter = locate(args)?;
    let mut st = open_state(args)?;
    let (plan, _) = rgs_app::plan_restore(&st, &adapter, snapshot_id)?;
    let label = plan.label.clone();

    if !args.yes {
        let snap = &plan.snapshot;
        println!("Plan (nothing changed yet):");
        println!("  unit     : {label} ({:?})", plan.kind);
        println!("  restore  : version #{snapshot_id} from {} ({}, {} bytes)", format_utc(snap.created_at), &snap.unit_hash.as_str()[..12], snap.total_size);
        if plan.current_exists {
            println!("  current  : will be backed up as a new version first, then replaced as a whole");
        } else {
            println!("  current  : not present on disk; the version will be created");
        }
        if !plan.blockers.is_empty() {
            println!("\nCannot restore right now:");
            for b in &plan.blockers {
                println!("  - {}", b.message);
            }
            return Ok(true);
        }
        println!("\nRe-run with --yes to restore. PCSX2 must be closed.");
        return Ok(false);
    }

    let (out, recovered) = rgs_app::execute_restore(&mut st, &adapter, snapshot_id)?;
    print_recovery(&recovered);
    if args.json {
        print_json(&out)?;
        return Ok(false);
    }
    match out {
        RestoreOutcome::AlreadyCurrent { .. } => println!("{label}: already identical to version #{snapshot_id}; nothing changed."),
        RestoreOutcome::Restored { pre_snapshot, .. } => {
            println!("{label}: restored version #{snapshot_id} and verified it.");
            if let Some(p) = pre_snapshot {
                println!("The previous local content is kept as version #{p} (`rgs restore --snapshot {p} --yes` undoes this).");
            }
        }
    }
    Ok(false)
}

fn cmd_export(args: &Args) -> CmdResult {
    let snapshot_id = args.snapshot.ok_or("export needs --snapshot <id>")?;
    let to = args.to.as_ref().ok_or("export needs --to <path>")?;
    let st = open_state(args)?;
    let dest = export(&st.db, &st.store, snapshot_id, to).map_err(|e| e.to_string())?;
    println!("Exported version #{snapshot_id} to {} (verified).", dest.display());
    Ok(false)
}

// ---------------------------------------------------------------- launch / watch

fn now_utc() -> String {
    format_utc(rgs_core::db::now())
}

/// Mode A: back up, start PCSX2, wait for it to exit, back up what changed.
fn cmd_launch(args: &Args) -> CmdResult {
    use rgs_app::launch::{run_session, SessionStep};
    let adapter = locate(args)?;
    let mut st = open_state(args)?;
    let exe = rgs_app::launch::pcsx2_exe(&st, args.pcsx2.as_deref()).ok_or("PCSX2 not found; pass --pcsx2 <path to pcsx2-qt>")?;
    if matches!(st.db.remote_server(), Ok(Some(_))) && auto_pull_enabled(&st) {
        match pull(&mut st, &adapter, true) {
            Ok(false) => {}
            Ok(true) => println!("[{}] Some server versions were not taken over (see above); playing with the saves on this computer.", now_utc()),
            Err(e) => println!("[{}] Server not checked: {e}. Playing with the saves on this computer.", now_utc()),
        }
    }
    let report = run_session(&mut st, &adapter, &exe, args.game.as_deref(), &args.extra, |step| match step {
        SessionStep::BackingUp => println!("[{}] Backing up before the session…", now_utc()),
        SessionStep::Started { command } => println!("[{}] Starting {command}", now_utc()),
        SessionStep::Exited { code } => println!("[{}] PCSX2 exited (code {}).", now_utc(), code.map_or("-".into(), |c| c.to_string())),
        SessionStep::WaitingForOtherPcsx2 => println!("[{}] Another PCSX2 process is still running; waiting up to 30 s…", now_utc()),
        SessionStep::BackingUpAfter => println!("[{}] Backing up after the session…", now_utc()),
    })?;
    print_recovery(&report.recovered);
    print_snap_lines(&report.before, true);
    if report.after_skipped {
        return Err("another PCSX2 process is still running; not taking the post-session backup now (run `rgs snapshot` later)".into());
    }
    println!("[{}] Session backup: {} unit(s) changed.", now_utc(), report.changed);
    print_snap_lines(&report.after, true);
    if !report.after_failed {
        push_if_paired(&mut st, &adapter, "after session");
    }
    Ok(report.after_failed)
}

/// Mode B skeleton: watch for PCSX2 sessions started by the user and back up after each one.
fn cmd_watch(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let mut st = open_state(args)?;
    let pid = profile_id(&st, &adapter)?;
    let interval = std::time::Duration::from_secs(args.interval.unwrap_or(5).max(1));
    let mut watcher = Watcher::new(args.settle.unwrap_or(2));
    println!("[{}] Watching {} (every {}s). Stop with Ctrl+C.", now_utc(), adapter.paths.data_root.display(), interval.as_secs());
    let mut tick: u64 = 0;
    loop {
        if args.iterations.is_some_and(|n| tick >= n) {
            return Ok(false);
        }
        if tick > 0 {
            std::thread::sleep(interval);
        }
        tick += 1;
        let running = Probe.running().map(|p| !p.is_empty()).unwrap_or(true);
        match watcher.observe(running) {
            WatchAction::Idle => {}
            WatchAction::SessionStarted => println!("[{}] PCSX2 is running; memory cards are left alone until it exits.", now_utc()),
            WatchAction::SnapshotNow => {
                let lock = match lock_and_gate(&st, pid, "watch backup") {
                    Ok(l) => l,
                    Err(e) => {
                        println!("[{}] Backup postponed: {e}", now_utc());
                        watcher.retry_later();
                        continue;
                    }
                };
                if let Ok(actions) = run_recovery(&mut st) {
                    print_recovery(&actions);
                }
                let report = adapter.scan();
                let lines = snapshot_all(&mut st, pid, &report, "watch");
                drop(lock);
                let changed = lines.iter().filter(|l| matches!(l.outcome, Some(SnapshotOutcome::Created { .. }))).count();
                println!("[{}] Backup: {changed} unit(s) changed.", now_utc());
                print_snap_lines(&lines, true);
                for f in report.discovery.findings.iter().filter(|f| f.severity >= Severity::Warning) {
                    println!("  {f}");
                }
                push_if_paired(&mut st, &adapter, "watch");
            }
        }
    }
}

// ---------------------------------------------------------------- crash leftovers (M6)

/// Resolves a PCSX2 crash leftover (`<card>.binx` / `.mc2x`, plan §4.5). Always backs the
/// leftover up first; never replaces the card without a pre-backup (restore engine).
fn cmd_orphan(args: &Args) -> CmdResult {
    let card = args.card.as_deref().ok_or("orphan needs --card <name>, e.g. --card Mcd001.bin")?;
    if args.convert == args.discard {
        return Err("choose exactly one of --convert or --discard".into());
    }
    let adapter = locate(args)?;
    let mut st = open_state(args)?;
    let pid = profile_id(&st, &adapter)?;
    let report = adapter.scan();
    let leftover = report
        .discovery
        .units
        .iter()
        .find(|u| u.kind == UnitKind::CrashLeftover && u.card_id == card)
        .ok_or(format!("no crash leftover found for '{card}'"))?;
    let leftover_path = leftover.root.join(&leftover.files[0].rel_path);

    if !args.yes {
        println!("Plan (nothing changed yet):");
        println!("  leftover : {} ({} bytes)", leftover_path.display(), leftover.files[0].size);
        println!("  1. back it up as a recovery version (if not already stored)");
        if args.convert {
            println!("  2. convert it to the no-ECC layout (drop the 16 spare bytes of every 528-byte page, as PCSX2 does on close)");
            println!("  3. back up the current '{card}' and replace it with the converted image (verified)");
            println!("  4. remove the leftover (its backup stays in the store)");
        } else {
            println!("  2. remove the leftover; '{card}' stays as it is (the leftover stays in the store)");
        }
        println!("\nTip: to look at the leftover first, `rgs export --snapshot <id> --to <name>.ps2` makes it a separate card");
        println!("(Phase 0 T5c: a leftover used as .ps2 card loads in PCSX2). Re-run with --yes to proceed.");
        return Ok(false);
    }

    let _lock = lock_and_gate(&st, pid, "resolve crash leftover")?;
    print_recovery(&run_recovery(&mut st)?);
    // 1. Back up the leftover.
    let leftover_snap = match snapshot_unit(&mut st.db, &st.store, pid, leftover, "crash leftover (recovery version)").map_err(|e| e.to_string())? {
        SnapshotOutcome::Created { snapshot_id, .. } | SnapshotOutcome::AlreadyCurrent { snapshot_id } => snapshot_id,
    };
    if !rgs_core::restore::snapshot_intact(&st.db, &st.store, leftover_snap) {
        return Err(format!("backup #{leftover_snap} of the leftover could not be verified; nothing changed"));
    }
    println!("Leftover backed up as version #{leftover_snap}.");

    if args.convert {
        // 2. Convert from the verified stored copy, not from the live file.
        let m = st.db.manifest(leftover_snap).map_err(|e| e.to_string())?;
        let raw = st.store.read_verified(&m.files[0].sha256).map_err(|e| e.to_string())?;
        let converted =
            rgs_pcsx2::format::strip_ecc(&raw).ok_or("the leftover does not have a raw PS2 card size; not converting (use `rgs export` instead)")?;
        let mc = &adapter.paths.memcards_dir;
        let work = rgs_pcsx2::validate::staging_dir(mc).join(format!("convert-{}", std::process::id()));
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
        let file = work.join(card);
        let write = (|| -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&file)?;
            f.write_all(&converted)?;
            f.sync_all()
        })();
        if let Err(e) = write {
            let _ = std::fs::remove_dir_all(&work);
            return Err(format!("writing the converted image: {e}"));
        }
        let unit = SaveUnit {
            adapter: "pcsx2".into(),
            card_id: card.to_string(),
            unit_key: card.to_string(),
            kind: UnitKind::NoEccImage,
            root: work.clone(),
            files: vec![rgs_adapter_api::UnitFile { rel_path: card.to_string(), size: converted.len() as u64 }],
            game_hint: None,
        };
        let conv = snapshot_unit(&mut st.db, &st.store, pid, &unit, &format!("converted from crash leftover (version #{leftover_snap})"));
        let _ = std::fs::remove_dir_all(&work);
        let conv_id = match conv.map_err(|e| e.to_string())? {
            SnapshotOutcome::Created { snapshot_id, .. } | SnapshotOutcome::AlreadyCurrent { snapshot_id } => snapshot_id,
        };
        println!("Converted image stored as version #{conv_id}.");
        // 3. Restore it over the card with the normal engine (pre-backup, staging, verify, swap).
        let current = report.discovery.units.iter().find(|u| u.kind == UnitKind::NoEccImage && u.card_id == card);
        let staging = rgs_pcsx2::validate::staging_dir(mc);
        let req =
            RestoreRequest { profile_id: pid, snapshot_id: conv_id, current, root: mc, kind: UnitKind::NoEccImage, adapter: "pcsx2", staging_base: &staging };
        let out = restore(&mut st.db, &st.store, &Pcsx2Env, &req, None).map_err(|e| format!("replacing '{card}' failed, leftover kept: {e}"))?;
        let _ = std::fs::remove_dir(&staging);
        match out {
            RestoreOutcome::Restored { pre_snapshot: Some(p), .. } => println!("'{card}' now holds the leftover's data; its previous content is version #{p}."),
            RestoreOutcome::Restored { pre_snapshot: None, .. } => println!("'{card}' created from the leftover's data."),
            RestoreOutcome::AlreadyCurrent { .. } => println!("'{card}' already had exactly this content."),
        }
    }

    // 4. Remove the leftover, only if it is still exactly what we backed up.
    check_quiescent(&Probe).map_err(|e| format!("{e}; leftover kept"))?;
    let (now_hash, _) = rgs_core::sha256_file(&leftover_path).map_err(|e| e.to_string())?;
    let m = st.db.manifest(leftover_snap).map_err(|e| e.to_string())?;
    if now_hash != m.files[0].sha256 || !rgs_core::restore::snapshot_intact(&st.db, &st.store, leftover_snap) {
        return Err("the leftover changed or its backup is not intact; leftover kept".into());
    }
    std::fs::remove_file(&leftover_path).map_err(|e| format!("could not remove {}: {e}", leftover_path.display()))?;
    st.db.log_event("orphan_removed", None, &format!("{} removed; backup is version #{leftover_snap}", leftover_path.display())).map_err(|e| e.to_string())?;
    println!("Removed {} (backup: version #{leftover_snap}). PCSX2 can be started again.", leftover_path.display());
    Ok(false)
}

// ---------------------------------------------------------------- saves

/// Per-card list of saves with titles (the same overview the GUI shows). Reads PCSX2 data only.
fn cmd_saves(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let st = open_state(args)?;
    let ov = rgs_app::overview::overview(&st, &adapter, args.pcsx2.as_deref())?;
    if args.json {
        print_json(&ov)?;
        return Ok(false);
    }
    print_location(&adapter);
    let status = |u: &rgs_app::overview::UnitView| match &u.status {
        Some(UnitStatus::New) => "new".to_string(),
        Some(UnitStatus::Unchanged) => "backed up".to_string(),
        Some(UnitStatus::Changed) => "changed since last backup".to_string(),
        Some(UnitStatus::Unreadable(e)) => format!("unreadable: {e}"),
        None => "not on disk".to_string(),
    };
    for c in &ov.cards {
        let refs = if c.referenced_by.is_empty() { String::new() } else { format!("  <- {}", c.referenced_by.join(", ")) };
        println!("\n{} ({:?}{}){refs}", c.card_id, c.kind, if c.formatted { "" } else { ", unformatted" });
        if let Some(u) = &c.card_unit {
            println!("  [whole card / metadata: {}, {} version(s)]", status(u), u.versions.len());
        }
        if let Some(e) = &c.read_error {
            println!("  could not read the save list: {e}");
        }
        if c.saves.is_empty() && c.formatted && c.read_error.is_none() {
            println!("  (no saves)");
        }
        for s in &c.saves {
            let title = s.title.as_deref().unwrap_or("(no title)");
            let serial = s.serial.as_deref().map(|g| format!(" [{g}]")).unwrap_or_default();
            let modified = s.modified.map(|t| format!("  {}", format_utc(t))).unwrap_or_default();
            let unit = s.unit.as_ref().map(|u| format!("  - {}, {} version(s)", status(u), u.versions.len())).unwrap_or_default();
            println!("  {title}{serial}  ({}, {} KiB){modified}{unit}", s.name, s.size.div_ceil(1024));
            if let Some(g) = &s.game {
                println!(
                    "      game: {} ({})",
                    g.path.display(),
                    match g.source {
                        rgs_app::launch::GameSource::Chosen => "chosen",
                        rgs_app::launch::GameSource::Pcsx2GameList => "PCSX2 game list",
                    }
                );
            }
        }
    }
    for (head, list) in [("Crash leftovers", &ov.leftovers), ("Stored versions of saves no longer on disk", &ov.gone)] {
        if !list.is_empty() {
            println!("\n{head}:");
            for u in list {
                println!("  {}  - {} version(s)", u.label, u.versions.len());
            }
        }
    }
    println!("\nPCSX2 game list: {:?}; PCSX2 program: {}", ov.game_list, ov.pcsx2_exe.as_deref().map_or("not found".into(), |p| p.display().to_string()));
    print_findings(&ov.findings);
    Ok(false)
}

// ---------------------------------------------------------------- server sync (ADR-0006)

fn default_device_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "RetroGameSync device".into())
}

fn cmd_server_pair(args: &Args, url: &str) -> CmdResult {
    use rgs_remote::PairingPoll;
    let st = open_state(args)?;
    let name = args.name.clone().unwrap_or_else(default_device_name);
    let p = rgs_remote::start_pairing(&st.db, url, &name).map_err(|e| e.to_string())?;
    println!("Pairing code:   {}", p.code);
    println!("\nOpen {} in your browser, sign in, go to Devices -> Pair and enter this code.", p.server_url());
    println!("The code is valid until {} and works once. Waiting… (Ctrl+C cancels)", format_utc(p.expires_at));
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        match p.poll(&st.db, &st.dir).map_err(|e| e.to_string())? {
            PairingPoll::Waiting => {}
            PairingPoll::Expired => return Err("the code expired or was locked after wrong attempts; run `rgs server pair` again".into()),
            PairingPoll::Completed(s) => {
                println!("\nPaired with {} as \"{}\" (device {}).", s.url, s.device_name, s.device_id);
                println!("New versions are uploaded after each `rgs launch` / `rgs watch` backup, or with `rgs server push`.");
                return Ok(false);
            }
        }
    }
}

fn cmd_server_status(args: &Args) -> CmdResult {
    let st = open_state(args)?;
    let Some(server) = st.db.remote_server().map_err(|e| e.to_string())? else {
        if args.json {
            print_json(&serde_json::json!({ "paired": false }))?;
        } else {
            println!("Not paired with a server. Everything stays on this computer.");
        }
        return Ok(false);
    };
    let info = rgs_remote::Session::open(&st.db, &st.dir).and_then(|mut s| s.device_info());
    if args.json {
        let (device, error) = match &info {
            Ok(d) => (serde_json::to_value(d).ok(), None),
            Err(e) => (None, Some(e.to_string())),
        };
        print_json(&serde_json::json!({ "paired": true, "server": server, "device": device, "error": error }))?;
        return Ok(info.is_err());
    }
    println!("Server:  {}\nDevice:  {} ({})\nPaired:  {}", server.url, server.device_name, server.device_id, format_utc(server.paired_at));
    match info {
        Ok(d) => {
            if let Some(until) = d.confirm_until {
                println!(
                    "Confirmed until: {}{}",
                    format_utc(until),
                    if d.confirmation_expired { " (expired: confirm this device in the dashboard)" } else { "" }
                );
            }
            println!("Remote launch: {}", if d.remote_launch_enabled { "on" } else { "off" });
            Ok(false)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn print_push(report: &rgs_remote::PushReport) {
    use rgs_remote::PushOutcome as O;
    for l in &report.lines {
        let label = rgs_app::unit_label(&l.card_id, &l.unit_key);
        let text = match &l.outcome {
            O::InSync { .. } => continue,
            O::Uploaded { version_id, blobs_uploaded } => format!("uploaded (server version {version_id}, {blobs_uploaded} new file(s))"),
            O::ConflictStored { version_id, .. } => {
                format!("CONFLICT: the server has a different newer version; this one was kept next to it (version {version_id}). Decide in the dashboard.")
            }
            O::ConflictPending { .. } => "conflict still open on the server (decide in the dashboard)".into(),
            O::RemoteNewer { version_id } => format!("the server has a newer version ({version_id}); take it over with `rgs server pull`"),
            O::LocalDeleted => "deleted here; the server copy is kept".into(),
            O::RemoteDeleted => "deleted on the server; not uploaded again automatically".into(),
            O::LimitReached => "not uploaded: the server's storage limit is reached (kept locally)".into(),
            O::Failed { error } => format!("FAILED: {error}"),
        };
        println!("  {label:<48} {text}");
    }
    let n = |f: fn(&O) -> bool| report.count(f);
    println!(
        "  {} uploaded, {} in sync, {} conflict(s), {} problem(s).",
        n(|o| matches!(o, O::Uploaded { .. })),
        n(|o| matches!(o, O::InSync { .. })),
        n(|o| matches!(o, O::ConflictStored { .. } | O::ConflictPending { .. })),
        report.failed()
    );
}

fn push(st: &mut State, adapter: &Pcsx2Adapter, note: &str) -> Result<rgs_remote::PushReport, String> {
    let pid = profile_id(st, adapter)?;
    let mut session = rgs_remote::Session::open(&st.db, &st.dir).map_err(|e| e.to_string())?;
    rgs_remote::push_all(&mut st.db, &st.store, &mut session, pid, "pcsx2", note).map_err(|e| e.to_string())
}

/// After a local backup: upload if paired. A failure never affects the local backup.
fn push_if_paired(st: &mut State, adapter: &Pcsx2Adapter, note: &str) {
    if !matches!(st.db.remote_server(), Ok(Some(_))) {
        return;
    }
    match push(st, adapter, note) {
        Ok(r) => {
            println!("[{}] Server upload:", now_utc());
            print_push(&r);
        }
        Err(e) => println!("[{}] Server upload skipped: {e}. The local backup is complete; run `rgs server push` later.", now_utc()),
    }
}

fn cmd_server_push(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let mut st = open_state(args)?;
    let report = push(&mut st, &adapter, args.reason.as_deref().unwrap_or("manual push"))?;
    if args.json {
        print_json(&report)?;
    } else {
        print_push(&report);
    }
    Ok(report.failed() > 0)
}

pub const SETTING_AUTO_PULL: &str = "server_pull_before_launch";

fn auto_pull_enabled(st: &State) -> bool {
    matches!(st.db.setting(SETTING_AUTO_PULL), Ok(Some(v)) if v == "on")
}

fn print_plan(plan: &rgs_remote::PullPlan) {
    for i in &plan.items {
        let what = if i.expected_local.is_some() { "newer version on the server" } else { "only on the server" };
        println!("  {:<48} {what} (version {}, {} bytes)", rgs_app::unit_label(&i.card_id, &i.unit_key), i.version_id, i.size);
    }
    for k in &plan.skipped {
        let why = match k.reason {
            "conflict" => "conflict: changed here and on the server; decide in the dashboard (`rgs server push` keeps both)",
            "crash_leftover" => "crash leftover; never restored in place",
            "remote_deleted" => "deleted on the server; the copy here is kept",
            "local_deleted" => "deleted here; not brought back automatically",
            other => other,
        };
        println!("  {:<48} skipped: {why}", rgs_app::unit_label(&k.card_id, &k.unit_key));
    }
}

/// Plans and (with `apply`) performs a pull. Returns true if something could not be applied.
fn pull(st: &mut State, adapter: &Pcsx2Adapter, apply: bool) -> Result<bool, String> {
    use rgs_app::GuardedRestore;
    if apply {
        // Back up first: the decision is taken against what is on disk now.
        rgs_app::backup_now(st, adapter, "before pull")?;
    }
    let pid = profile_id(st, adapter)?;
    let mut session = rgs_remote::Session::open(&st.db, &st.dir).map_err(|e| e.to_string())?;
    let plan = rgs_remote::plan_pull(&st.db, &mut session, pid, "pcsx2").map_err(|e| e.to_string())?;
    if plan.items.is_empty() && plan.skipped.is_empty() {
        println!("[{}] Nothing to take over from the server.", now_utc());
        return Ok(false);
    }
    println!("[{}] From the server:", now_utc());
    print_plan(&plan);
    if !apply || plan.items.is_empty() {
        if !plan.items.is_empty() {
            println!("\nRun again with --yes to download and restore these versions (current saves are backed up first).");
        }
        return Ok(false);
    }
    let root = adapter.paths.memcards_dir.to_string_lossy().into_owned();
    let mut problems = false;
    for item in &plan.items {
        let label = rgs_app::unit_label(&item.card_id, &item.unit_key);
        let fetched = match rgs_remote::fetch(&mut st.db, &st.store, &mut session, pid, item, &root) {
            Ok(f) => f,
            Err(e @ (rgs_remote::RemoteError::Network(_) | rgs_remote::RemoteError::DeviceRevoked)) => return Err(e.to_string()),
            Err(e) => {
                println!("  {label:<48} FAILED to download: {e}. Nothing changed.");
                problems = true;
                continue;
            }
        };
        match rgs_app::execute_restore_if_unchanged(st, adapter, fetched.snapshot_id, item.expected_local.as_ref()) {
            Ok(GuardedRestore::Done { outcome, recovered }) => {
                print_recovery(&recovered);
                rgs_remote::record_applied(&mut st.db, &fetched).map_err(|e| e.to_string())?;
                let how = match outcome {
                    RestoreOutcome::Restored { pre_snapshot: Some(p), .. } => format!("taken over (previous content kept as version #{p})"),
                    RestoreOutcome::Restored { .. } => "taken over".into(),
                    RestoreOutcome::AlreadyCurrent { .. } => "already identical".into(),
                };
                println!("  {label:<48} {how}");
            }
            Ok(GuardedRestore::LocalChanged { detail }) => {
                println!("  {label:<48} not taken over: {detail}");
                problems = true;
            }
            Err(e) => {
                println!("  {label:<48} not taken over: {e}");
                problems = true;
            }
        }
    }
    Ok(problems)
}

fn cmd_server_pull(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let mut st = open_state(args)?;
    pull(&mut st, &adapter, args.yes)
}

fn cmd_server_auto_pull(args: &Args, value: &str) -> CmdResult {
    let st = open_state(args)?;
    match value {
        "on" | "off" => st.db.set_setting(SETTING_AUTO_PULL, value).map_err(|e| e.to_string())?,
        _ => return Err("auto-pull needs on or off".into()),
    }
    println!("Taking over newer server versions before `rgs launch`: {value}.");
    Ok(false)
}

fn cmd_server_unpair(args: &Args) -> CmdResult {
    let mut st = open_state(args)?;
    let Some(server) = st.db.remote_server().map_err(|e| e.to_string())? else {
        println!("Not paired with a server.");
        return Ok(false);
    };
    if !args.yes {
        println!("This forgets {} and this device's key. Local versions are kept; nothing is deleted on the server.", server.url);
        println!("Also remove the device in the server's dashboard. Run again with --yes to unpair.");
        return Ok(false);
    }
    rgs_remote::unpair(&mut st.db, &st.dir).map_err(|e| e.to_string())?;
    println!("Unpaired from {}. Remove \"{}\" in the server's dashboard as well.", server.url, server.device_name);
    Ok(false)
}

fn run_server(mut argv: impl Iterator<Item = String>) -> Result<CmdResult, String> {
    let sub = argv.next().ok_or("server needs a subcommand: pair, status, push, pull, auto-pull, unpair")?;
    if sub == "pair" {
        let url = argv.next().filter(|u| !u.starts_with("--")).ok_or("server pair needs the server address, e.g. rgs server pair https://saves.example.org")?;
        let args = parse_args(argv)?;
        return Ok(cmd_server_pair(&args, &url));
    }
    if sub == "auto-pull" {
        let value = argv.next().ok_or("server auto-pull needs on or off")?;
        let args = parse_args(argv)?;
        return Ok(cmd_server_auto_pull(&args, &value));
    }
    let args = parse_args(argv)?;
    Ok(match sub.as_str() {
        "status" => cmd_server_status(&args),
        "push" => cmd_server_push(&args),
        "pull" => cmd_server_pull(&args),
        "unpair" => cmd_server_unpair(&args),
        other => return Err(format!("unknown server subcommand '{other}'")),
    })
}

fn exit(r: CmdResult) -> ExitCode {
    match r {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(2),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let mut argv = std::env::args().skip(1);
    let cmd = argv.next();
    if cmd.as_deref() == Some("server") {
        return match run_server(argv) {
            Ok(r) => exit(r),
            Err(e) => {
                eprintln!("error: {e}\n\n{USAGE}");
                ExitCode::from(1)
            }
        };
    }
    let run: fn(&Args) -> CmdResult = match cmd.as_deref() {
        Some("scan") => cmd_scan,
        Some("status") => cmd_status,
        Some("saves") => cmd_saves,
        Some("snapshot") => cmd_snapshot,
        Some("history") => cmd_history,
        Some("verify") => cmd_verify,
        Some("restore") => cmd_restore,
        Some("export") => cmd_export,
        Some("recover") => cmd_recover,
        Some("launch") => cmd_launch,
        Some("watch") => cmd_watch,
        Some("orphan") => cmd_orphan,
        Some("--version") | Some("-V") => {
            println!("rgs {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("--help") | Some("-h") | None => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(other) => {
            eprintln!("error: unknown command '{other}'\n\n{USAGE}");
            return ExitCode::from(1);
        }
    };
    let args = match parse_args(argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE}");
            return ExitCode::from(1);
        }
    };
    exit(run(&args))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Result<Args, String> {
        parse_args(v.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_options() {
        let a = p(&["--data-root", "X", "--hash", "--json", "--state", "S", "--reason", "before launch"]).unwrap();
        assert_eq!(a.opts.data_root, Some(PathBuf::from("X")));
        assert_eq!(a.state, Some(PathBuf::from("S")));
        assert_eq!(a.reason.as_deref(), Some("before launch"));
        assert!(a.hash && a.json);
    }

    #[test]
    fn passes_everything_after_double_dash_to_pcsx2() {
        let a = p(&["--game", "g.chd", "--", "-fullscreen", "--yes"]).unwrap();
        assert_eq!(a.game, Some(PathBuf::from("g.chd")));
        assert_eq!(a.extra, vec![std::ffi::OsString::from("-fullscreen"), "--yes".into()]);
        assert!(!a.yes, "options after -- belong to PCSX2");
    }

    #[test]
    fn rejects_bad_input() {
        assert!(p(&["--data-root"]).is_err());
        assert!(p(&["--bogus"]).is_err());
        assert!(p(&["--data-root", "X", "--datapath", "Y"]).is_err());
    }
}
