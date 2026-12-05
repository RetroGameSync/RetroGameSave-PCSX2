// SPDX-License-Identifier: AGPL-3.0-or-later
//! `rgs` — RetroGameSync command-line client.
//!
//! Phase 1 M3. None of these commands writes to PCSX2 data:
//! - `scan`     lists cards, slots, units and findings
//! - `status`   compares every unit with its latest local snapshot (content hashes only)
//! - `snapshot` copies new or changed units into the local snapshot store
//! - `history`  lists stored versions
//! - `verify`   re-hashes every stored version

use rgs_adapter_api::{SaveUnit, Severity, UnitKind};
use rgs_core::db::StateDb;
use rgs_core::manifest::UnitManifest;
use rgs_core::snapshot::{assess, snapshot_unit, verify_all, SnapshotOutcome, UnitStatus};
use rgs_core::restore::{export, recover, restore, RecoveryAction, RestoreEnv, RestoreOutcome, RestoreRequest};
use rgs_core::session::{check_quiescent, ProcessProbe, SessionLock, WatchAction, Watcher};
use rgs_core::store::Store;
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
    rgs history  [LOCATION] [--state <dir>] [--json]
    rgs verify   [--state <dir>] [--json]
    rgs restore  --snapshot <id> [LOCATION] [--state <dir>] [--yes] [--json]
    rgs export   --snapshot <id> --to <path> [--state <dir>]
    rgs recover  [LOCATION] [--state <dir>]
    rgs launch   [LOCATION] [--state <dir>] [--pcsx2 <exe>] [--game <image>] [-- <PCSX2 options>]
    rgs watch    [LOCATION] [--state <dir>] [--interval <s>] [--settle <n>]
    rgs orphan   --card <name> (--convert | --discard) [LOCATION] [--state <dir>] [--yes]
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
    --json              machine-readable output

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
    Pcsx2Adapter::locate(&args.opts).map_err(|e| e.to_string())
}

struct State {
    db: StateDb,
    store: Store,
    dir: PathBuf,
}

fn open_state(args: &Args) -> Result<State, String> {
    let dir = match &args.state {
        Some(d) => d.clone(),
        None => dirs::data_local_dir().ok_or("cannot determine the local app data folder; use --state")?.join("RetroGameSync"),
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let store = Store::open(dir.join("store")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let db = StateDb::open(&dir.join("state.db")).map_err(|e| format!("state database: {e}"))?;
    Ok(State { db, store, dir })
}

/// Profile key: the absolute data root path (not canonicalized, so it matches what the user passed).
fn profile_id(st: &State, adapter: &Pcsx2Adapter) -> Result<i64, String> {
    let abs = std::path::absolute(&adapter.paths.data_root).unwrap_or_else(|_| adapter.paths.data_root.clone());
    st.db.profile_id("pcsx2", &abs.to_string_lossy()).map_err(|e| e.to_string())
}

fn unit_label(u: &SaveUnit) -> String {
    if u.card_id == u.unit_key { u.card_id.clone() } else { format!("{} :: {}", u.card_id, u.unit_key) }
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

fn checksum_only_change(st: &State, unit: &SaveUnit, head_id: i64) -> bool {
    if unit.kind != UnitKind::RawImage || unit.files.len() != 1 {
        return false;
    }
    let Ok(m) = st.db.manifest(head_id) else { return false };
    let Some(old) = m.files.first() else { return false };
    let Ok(old) = st.store.read_verified(&old.sha256) else { return false };
    let Ok(new) = std::fs::read(unit.root.join(&unit.files[0].rel_path)) else { return false };
    rgs_pcsx2::format::differs_only_in_checksum(&old, &new)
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

#[derive(Serialize)]
pub(crate) struct SnapLine {
    card_id: String,
    unit_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<SnapshotOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Snapshots every discovered unit. Caller must hold the session lock and have checked the gate.
fn snapshot_all(st: &mut State, pid: i64, report: &rgs_pcsx2::discover::ScanReport, reason: &str) -> Vec<SnapLine> {
    report
        .discovery
        .units
        .iter()
        .map(|u| match snapshot_unit(&mut st.db, &st.store, pid, u, reason) {
            Ok(o) => SnapLine { card_id: u.card_id.clone(), unit_key: u.unit_key.clone(), outcome: Some(o), error: None },
            Err(e) => SnapLine { card_id: u.card_id.clone(), unit_key: u.unit_key.clone(), outcome: None, error: Some(e.to_string()) },
        })
        .collect()
}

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

/// Takes the session lock and checks that PCSX2 is not running.
fn lock_and_gate(st: &State, pid: i64, purpose: &str) -> Result<SessionLock, String> {
    let lock = SessionLock::try_acquire(&st.dir, pid, purpose).map_err(|e| e.to_string())?;
    check_quiescent(&Probe).map_err(|e| format!("{e}; close PCSX2 first (memory cards may be mid-write)"))?;
    Ok(lock)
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
            println!("  #{:<5} {}  {}  {:>9} bytes  {} file(s)  {}", s.id, format_utc(s.created_at), &s.unit_hash.as_str()[..12], s.total_size, s.file_count, s.reason);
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

/// PCSX2 services for the restore engine.
struct Pcsx2Env;

impl RestoreEnv for Pcsx2Env {
    fn quiescent(&self) -> Result<(), String> {
        check_quiescent(&Probe)
    }
    fn validate(&self, staged: &SaveUnit) -> Vec<rgs_adapter_api::Finding> {
        rgs_pcsx2::validate::validate_staged(staged)
    }
}

fn run_recovery(st: &mut State) -> Result<Vec<RecoveryAction>, String> {
    recover(&mut st.db, &st.store, &Pcsx2Env).map_err(|e| format!("recovery of interrupted restores failed: {e}"))
}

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
    let pid = profile_id(&st, &adapter)?;
    let (unit_id, card_id, unit_key) = st.db.snapshot_unit_info(snapshot_id).map_err(|e| e.to_string())?.ok_or(format!("snapshot #{snapshot_id} not found"))?;
    if !st.db.units(pid).map_err(|e| e.to_string())?.iter().any(|u| u.id == unit_id) {
        return Err(format!("snapshot #{snapshot_id} belongs to a different PCSX2 data folder"));
    }
    let snap = st.db.snapshot(snapshot_id).map_err(|e| e.to_string())?.ok_or("snapshot vanished")?;
    let kind_s = st.db.units(pid).map_err(|e| e.to_string())?.into_iter().find(|u| u.id == unit_id).map(|u| u.kind).unwrap_or_default();
    let kind: UnitKind = serde_json::from_value(serde_json::Value::String(kind_s.clone())).map_err(|_| format!("unknown unit kind '{kind_s}'"))?;

    let report = adapter.scan();
    let mc = &adapter.paths.memcards_dir;
    let root = match kind {
        UnitKind::FolderSaveDir | UnitKind::FolderCardMeta => mc.join(&card_id),
        UnitKind::RawImage | UnitKind::NoEccImage | UnitKind::CrashLeftover => mc.clone(),
    };
    let current = report.discovery.units.iter().find(|u| u.card_id == card_id && u.unit_key == unit_key);
    let label = if card_id == unit_key { card_id.clone() } else { format!("{card_id} :: {unit_key}") };

    let errors: Vec<_> = report.discovery.findings.iter().filter(|f| f.severity == Severity::Error).collect();
    if !errors.is_empty() {
        for e in &errors {
            eprintln!("  {e}");
        }
        return Err("blocking findings in this PCSX2 data folder; resolve them before restoring".into());
    }
    if matches!(kind, UnitKind::FolderSaveDir) && !root.join("_pcsx2_superblock").is_file() {
        return Err(format!("folder card {} does not exist here; use `rgs export` instead", root.display()));
    }

    if !args.yes {
        println!("Plan (nothing changed yet):");
        println!("  unit     : {label} ({kind_s})");
        println!("  restore  : version #{snapshot_id} from {} ({}, {} bytes)", format_utc(snap.created_at), &snap.unit_hash.as_str()[..12], snap.total_size);
        match current {
            Some(_) => println!("  current  : will be backed up as a new version first, then replaced as a whole"),
            None => println!("  current  : not present on disk; the version will be created"),
        }
        println!("\nRe-run with --yes to restore. PCSX2 must be closed.");
        return Ok(false);
    }

    let _lock = lock_and_gate(&st, pid, "restore")?;
    print_recovery(&run_recovery(&mut st)?);
    let staging = rgs_pcsx2::validate::staging_dir(mc);
    let req = RestoreRequest { profile_id: pid, snapshot_id, current, root: &root, kind, adapter: "pcsx2", staging_base: &staging };
    let out = restore(&mut st.db, &st.store, &Pcsx2Env, &req, None).map_err(|e| e.to_string())?;
    // Remove the empty staging base again so the memcards folder stays as PCSX2 left it.
    let _ = std::fs::remove_dir(&staging);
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

/// Real PCSX2 process probe (name-based, see `rgs_pcsx2::process`).
struct Probe;

impl ProcessProbe for Probe {
    fn running(&self) -> std::io::Result<Vec<String>> {
        rgs_pcsx2::process::running_pcsx2()
    }
}

fn now_utc() -> String {
    format_utc(rgs_core::db::now())
}

/// Mode A: back up, start PCSX2, wait for it to exit, back up what changed.
fn cmd_launch(args: &Args) -> CmdResult {
    let adapter = locate(args)?;
    let exe = args.pcsx2.clone().or_else(rgs_pcsx2::launch::default_exe).ok_or("PCSX2 not found; pass --pcsx2 <path to pcsx2-qt>")?;
    let pargs = rgs_pcsx2::launch::launch_args(&adapter.paths, args.game.as_deref(), &args.extra)?;
    let mut st = open_state(args)?;
    let pid = profile_id(&st, &adapter)?;
    // The lock is held for the whole session: no restore can run while PCSX2 uses the cards.
    let _lock = lock_and_gate(&st, pid, "launch session")?;
    print_recovery(&run_recovery(&mut st)?);
    let open = st.db.journal_open().map_err(|e| e.to_string())?;
    if !open.is_empty() {
        return Err(format!("{} interrupted restore(s) need attention (see `rgs recover`); not starting PCSX2", open.len()));
    }

    let report = adapter.scan();
    // Back up first (this also secures crash leftovers as recovery versions, plan §4.5), then decide.
    println!("[{}] Backing up before the session…", now_utc());
    let pre = snapshot_all(&mut st, pid, &report, "before launch");
    print_snap_lines(&pre, true);
    if report.discovery.has_blocking_findings() {
        print_findings(&report.discovery.findings);
        return Err("not starting PCSX2: resolve the errors above first (PCSX2 would overwrite crash leftovers); see `rgs orphan`".into());
    }
    if pre.iter().any(|l| l.error.is_some()) {
        return Err("not starting PCSX2: the pre-launch backup failed for some units".into());
    }

    println!("[{}] Starting {} {}", now_utc(), exe.display(), pargs.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" "));
    let status = std::process::Command::new(&exe).args(&pargs).status().map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    println!("[{}] PCSX2 exited ({status}).", now_utc());

    // Process exit = cards closed and flushed (Phase 0 [R]). Make sure no other instance is still running.
    let mut waited = 0;
    while check_quiescent(&Probe).is_err() {
        if waited >= 30 {
            return Err("another PCSX2 process is still running; not taking the post-session backup now (run `rgs snapshot` later)".into());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        waited += 1;
    }
    let report = adapter.scan();
    let post = snapshot_all(&mut st, pid, &report, "after session");
    let changed = post.iter().filter(|l| matches!(l.outcome, Some(SnapshotOutcome::Created { .. }))).count();
    println!("[{}] Session backup: {changed} unit(s) changed.", now_utc());
    print_snap_lines(&post, true);
    print_findings(&report.discovery.findings);
    let failed = post.iter().any(|l| l.error.is_some());
    Ok(failed || report.discovery.has_blocking_findings())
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
        let converted = rgs_pcsx2::format::strip_ecc(&raw).ok_or("the leftover does not have a raw PS2 card size; not converting (use `rgs export` instead)")?;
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
        let req = RestoreRequest { profile_id: pid, snapshot_id: conv_id, current, root: mc, kind: UnitKind::NoEccImage, adapter: "pcsx2", staging_base: &staging };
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

fn main() -> ExitCode {
    let mut argv = std::env::args().skip(1);
    let cmd = argv.next();
    let run: fn(&Args) -> CmdResult = match cmd.as_deref() {
        Some("scan") => cmd_scan,
        Some("status") => cmd_status,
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
    match run(&args) {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(2),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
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
