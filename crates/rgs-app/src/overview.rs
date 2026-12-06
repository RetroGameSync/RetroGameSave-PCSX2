// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read-only overview of a PCSX2 profile for display: cards, the saves on them (with titles from
//! `icon.sys`, never images), their sync status and stored versions.
//!
//! Nothing here writes to PCSX2 data. The state database is touched only to record units as seen
//! (same as `rgs status`).

use crate::launch::{pcsx2_exe, GameIndex, GameListStatus, GameRef, GameView};
use crate::{checksum_only_change, profile_id, unit_label, Probe, State};
use rgs_adapter_api::{Finding, SaveUnit, UnitKind};
use rgs_core::db::{JournalRow, SnapshotRow};
use rgs_core::session::ProcessProbe;
use rgs_core::snapshot::{assess, UnitStatus};
use rgs_pcsx2::discover::CardKind;
use rgs_pcsx2::mcfs::PsTime;
use rgs_pcsx2::{format, iconsys, mcfs, Pcsx2Adapter};
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;

/// A sync unit with its status and stored versions.
#[derive(Debug, Clone, Serialize)]
pub struct UnitView {
    pub card_id: String,
    pub unit_key: String,
    pub label: String,
    pub kind: String,
    /// `None` for units that exist only in the history (no longer on disk).
    pub status: Option<UnitStatus>,
    /// Raw images: the only difference to the last version is PCSX2's checksum field.
    pub checksum_only: bool,
    /// Version the content on disk was last recorded as (head snapshot).
    pub head: Option<i64>,
    /// Newest first.
    pub versions: Vec<SnapshotRow>,
}

/// One save as shown to the user.
#[derive(Debug, Clone, Serialize)]
pub struct SaveView {
    /// Directory name on the card, e.g. `BESLES-52831syberia2`.
    pub name: String,
    pub title: Option<String>,
    pub serial: Option<String>,
    pub size: u64,
    /// Last change as Unix seconds. Image cards: the PS2 timestamp on the card, read as Japan
    /// time (UTC+9) — matches PCSX2 2.8.2 at runtime [R]. Folder cards: newest file mtime.
    pub modified: Option<i64>,
    /// Folder cards: the save's own sync unit. Raw/no-ECC images: `None` (the whole image is one unit).
    pub unit: Option<UnitView>,
    /// Game image this save would be played with (launcher), if known.
    pub game: Option<GameRef>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardView {
    pub card_id: String,
    pub kind: CardKind,
    pub formatted: bool,
    pub referenced_by: Vec<String>,
    pub saves: Vec<SaveView>,
    /// Image cards: the whole image. Folder cards: the card metadata unit.
    pub card_unit: Option<UnitView>,
    /// Why the save list could not be read, if so.
    pub read_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub data_root: PathBuf,
    pub memcards_dir: PathBuf,
    pub state_dir: PathBuf,
    /// Names of running PCSX2 processes; empty if none. `Err` text if the check failed.
    pub pcsx2_running: Result<Vec<String>, String>,
    pub cards: Vec<CardView>,
    /// Crash leftovers (`*.binx`/`*.mc2x`) — never restored in place.
    pub leftovers: Vec<UnitView>,
    /// Units with stored versions that are no longer on disk (deleted saves or cards).
    pub gone: Vec<UnitView>,
    pub findings: Vec<Finding>,
    /// Interrupted restores waiting for recovery.
    pub open_restores: Vec<JournalRow>,
    /// PCSX2's game list cache (used to find the game for a save).
    pub game_list: GameListStatus,
    /// PCSX2 program used by the launcher, if found.
    pub pcsx2_exe: Option<PathBuf>,
    /// Playable games (PCSX2 game list and the user's own choices), for the games page.
    pub games: Vec<GameView>,
}

fn newest_first(mut v: Vec<SnapshotRow>) -> Vec<SnapshotRow> {
    v.sort_by_key(|s| std::cmp::Reverse(s.id));
    v
}

fn unit_view(st: &State, pid: i64, u: &SaveUnit) -> UnitView {
    let kind = serde_json::to_value(u.kind).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    let (status, versions, checksum_only, head) = match assess(&st.db, pid, u) {
        Ok(a) => {
            let versions = newest_first(st.db.snapshots(a.unit_id).unwrap_or_default());
            let cso = a.status == UnitStatus::Changed && a.head.as_ref().is_some_and(|h| checksum_only_change(st, u, h.id));
            (Some(a.status), versions, cso, a.head.as_ref().map(|h| h.id))
        }
        Err(e) => (Some(UnitStatus::Unreadable(e.to_string())), Vec::new(), false, None),
    };
    UnitView {
        card_id: u.card_id.clone(),
        unit_key: u.unit_key.clone(),
        label: unit_label(&u.card_id, &u.unit_key),
        kind,
        status,
        checksum_only,
        head,
        versions,
    }
}

/// PS2 card timestamps are Japan time (UTC+9).
fn ps_time_unix(t: PsTime) -> Option<i64> {
    rgs_core::time::unix_from_civil(t.year as i64, t.month as u32, t.day as u32, t.hour as u32, t.minute as u32, t.second as u32).map(|s| s - 9 * 3600)
}

fn newest_mtime(root: &std::path::Path, u: &SaveUnit) -> Option<i64> {
    u.files
        .iter()
        .filter_map(|f| std::fs::metadata(root.join(&f.rel_path)).ok()?.modified().ok())
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .max()
}

fn folder_save_title(dir: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(dir.join("icon.sys")).ok()?;
    iconsys::title(&bytes)
}

fn image_saves(path: &std::path::Path) -> Result<Vec<SaveView>, String> {
    let img = std::fs::read(path).map_err(|e| e.to_string())?;
    let saves = mcfs::list_saves(&img)?;
    Ok(saves
        .into_iter()
        .map(|s| SaveView {
            title: s.icon_sys.as_deref().and_then(iconsys::title),
            serial: if s.is_dir { format::serial_from_save_dir(&s.name) } else { None },
            size: s.total_size,
            modified: s.modified.and_then(ps_time_unix),
            unit: None,
            game: None,
            name: s.name,
        })
        .collect())
}

/// Builds the overview. Reads PCSX2 data only.
/// `explicit_exe`: PCSX2 program given on the command line, if any.
pub fn overview(st: &State, adapter: &Pcsx2Adapter, explicit_exe: Option<&std::path::Path>) -> Result<Overview, String> {
    let pid = profile_id(st, adapter)?;
    let report = adapter.scan();
    let units = &report.discovery.units;
    let mut seen: HashSet<(String, String)> = HashSet::new();

    let mut cards = Vec::new();
    for c in &report.cards {
        let mut saves = Vec::new();
        let mut card_unit = None;
        let mut read_error = None;
        match c.kind {
            CardKind::Folder => {
                for u in units.iter().filter(|u| u.card_id == c.card_id) {
                    seen.insert((u.card_id.clone(), u.unit_key.clone()));
                    let view = unit_view(st, pid, u);
                    match u.kind {
                        UnitKind::FolderSaveDir => saves.push(SaveView {
                            name: u.unit_key.clone(),
                            title: folder_save_title(&u.root.join(&u.unit_key)),
                            serial: u.game_hint.clone(),
                            size: u.files.iter().map(|f| f.size).sum(),
                            modified: newest_mtime(&u.root, u),
                            unit: Some(view),
                            game: None,
                        }),
                        UnitKind::FolderCardMeta => card_unit = Some(view),
                        _ => {}
                    }
                }
            }
            CardKind::Raw | CardKind::NoEcc => {
                if let Some(u) = units.iter().find(|u| u.card_id == c.card_id && matches!(u.kind, UnitKind::RawImage | UnitKind::NoEccImage)) {
                    seen.insert((u.card_id.clone(), u.unit_key.clone()));
                    card_unit = Some(unit_view(st, pid, u));
                }
                if c.formatted {
                    match image_saves(&c.path) {
                        Ok(s) => saves = s,
                        Err(e) => read_error = Some(e),
                    }
                }
            }
        }
        saves.sort_by_key(|s| s.title.as_deref().unwrap_or(&s.name).to_lowercase());
        cards.push(CardView {
            card_id: c.card_id.clone(),
            kind: c.kind,
            formatted: c.formatted,
            referenced_by: c.referenced_by.clone(),
            saves,
            card_unit,
            read_error,
        });
    }

    let games = GameIndex::load(st, adapter)?;
    for s in cards.iter_mut().flat_map(|c| c.saves.iter_mut()) {
        s.game = s.serial.as_deref().and_then(|serial| games.resolve(serial));
    }

    let mut leftovers = Vec::new();
    for u in units {
        if seen.insert((u.card_id.clone(), u.unit_key.clone())) {
            leftovers.push(unit_view(st, pid, u));
        }
    }

    let mut gone = Vec::new();
    for r in st.db.units(pid).map_err(|e| e.to_string())? {
        if seen.contains(&(r.card_id.clone(), r.unit_key.clone())) {
            continue;
        }
        let versions = newest_first(st.db.snapshots(r.id).unwrap_or_default());
        if versions.is_empty() {
            continue;
        }
        gone.push(UnitView {
            label: unit_label(&r.card_id, &r.unit_key),
            card_id: r.card_id,
            unit_key: r.unit_key,
            kind: r.kind,
            status: None,
            checksum_only: false,
            head: None,
            versions,
        });
    }

    Ok(Overview {
        data_root: adapter.paths.data_root.clone(),
        memcards_dir: adapter.paths.memcards_dir.clone(),
        state_dir: st.dir.clone(),
        pcsx2_running: Probe.running().map_err(|e| e.to_string()),
        cards,
        leftovers,
        gone,
        findings: report.discovery.findings.clone(),
        open_restores: st.db.journal_open().map_err(|e| e.to_string())?,
        games: games.games(),
        game_list: games.status,
        pcsx2_exe: pcsx2_exe(st, explicit_exe),
    })
}
