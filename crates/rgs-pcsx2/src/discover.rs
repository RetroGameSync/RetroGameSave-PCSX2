// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read-only discovery of PCSX2 memory cards and their sync units (plan M2).
//!
//! Unit rules (architecture-proposal §6.3, confirmed by Phase 0 T1b/T8):
//! - Folder card: one unit per top-level save directory, containing every file below it
//!   (data files, `_pcsx2_index`, `_pcsx2_meta/…`, `_pcsx2_meta_directory`, subdirectories),
//!   **excluding** `_pcsx2_deleted_*` tombstones and `*.invalid.bak` backups.
//!   Plus one card-meta unit holding `_pcsx2_superblock`.
//! - Raw / PS1 image (`.ps2`, `.mcd`, `.mcr`, …): one unit = the whole file.
//! - No-ECC image (`.bin`, `.mc2`): one unit = the whole file. If `<name>x` exists, PCSX2 crashed
//!   while the card was open; the orphan holds the newest data and is overwritten by PCSX2 at the
//!   next start (Phase 0 T5c [R]). This is reported as a blocking error.
//!
//! Nothing in this module writes to the file system.

use crate::config::{read_slots, Pcsx2Paths, SlotConfig};
use crate::format::{self, ImageLayout};
use crate::ini::Ini;
use rgs_adapter_api::{Discovery, Finding, SaveUnit, Severity, UnitFile, UnitKind};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const ADAPTER_ID: &str = "pcsx2";
const SUPERBLOCK: &str = "_pcsx2_superblock";
const CARD_META_KEY: &str = "_card";
/// Extensions PCSX2 lists as memory cards (`FileMcd_GetAvailableCards`), compared case-insensitively here.
const CARD_EXTS: [&str; 5] = ["ps2", "mcd", "mcr", "bin", "mc2"];
/// Approximate data capacity of an 8 MB folder card: 7999 clusters × 1 KiB (`GetAmountDataClusters`) [V].
const FOLDER_CARD_CAPACITY: u64 = 7999 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Folder,
    Raw,
    NoEcc,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardInfo {
    /// Path relative to the memcards folder, `/`-separated. Stable across devices.
    pub card_id: String,
    pub path: PathBuf,
    pub kind: CardKind,
    pub layout: Option<ImageLayout>,
    pub formatted: bool,
    /// Slot references, e.g. `"Slot 1"` or `"Slot 1 (game settings SLES-52831_14B75414.ini)"`.
    pub referenced_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ScanReport {
    pub cards: Vec<CardInfo>,
    pub slots: Vec<SlotConfig>,
    pub discovery: Discovery,
}

fn rel_id(base: &Path, p: &Path) -> String {
    p.strip_prefix(base).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

fn ext_lower(p: &Path) -> Option<String> {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())
}

fn read_head(p: &Path, n: usize) -> std::io::Result<Vec<u8>> {
    let mut f = fs::File::open(p)?;
    let mut buf = vec![0u8; n];
    let mut read = 0;
    while read < n {
        let k = f.read(&mut buf[read..])?;
        if k == 0 {
            break;
        }
        read += k;
    }
    buf.truncate(read);
    Ok(buf)
}

/// Recursively lists files below `dir`, returning `/`-separated paths relative to `base`, sorted.
fn list_files(base: &Path, dir: &Path, out: &mut Vec<(String, u64)>) -> std::io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let ft = e.file_type()?;
        let p = e.path();
        if ft.is_dir() {
            list_files(base, &p, out)?;
        } else if ft.is_file() {
            out.push((rel_id(base, &p), e.metadata()?.len()));
        }
    }
    Ok(())
}

fn is_tombstone(name: &str) -> bool {
    name.starts_with("_pcsx2_deleted_")
}

fn is_invalid_backup(name: &str) -> bool {
    name.ends_with(".invalid.bak")
}

/// Collects slot references from the base INI and every per-game INI.
fn slot_references(paths: &Pcsx2Paths, base: Option<&Ini>, findings: &mut Vec<Finding>) -> (Vec<SlotConfig>, HashMap<String, Vec<String>>) {
    let slots = read_slots(base, None);
    let mut refs: HashMap<String, Vec<String>> = HashMap::new();
    for s in slots.iter().filter(|s| s.enabled && !s.filename.is_empty()) {
        refs.entry(normalize_card_name(&s.filename)).or_default().push(s.label.clone());
    }
    if let Ok(rd) = fs::read_dir(&paths.gamesettings_dir) {
        let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| ext_lower(p).as_deref() == Some("ini")).collect();
        files.sort();
        for gp in files {
            match Ini::load(&gp) {
                Ok(Some(game)) => {
                    let layered = read_slots(base, Some(&game));
                    for (g, b) in layered.iter().zip(slots.iter()) {
                        if g != b && g.enabled && !g.filename.is_empty() {
                            let name = gp.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            refs.entry(normalize_card_name(&g.filename)).or_default().push(format!("{} (game settings {name})", g.label));
                        }
                    }
                }
                Ok(None) => {}
                Err(e) => findings.push(Finding::new(Severity::Warning, "pcsx2.gamesettings_unreadable", e.to_string()).at(&gp)),
            }
        }
    }
    (slots, refs)
}

fn normalize_card_name(n: &str) -> String {
    n.replace('\\', "/")
}

/// Scans the memcards folder. Never writes.
pub fn scan(paths: &Pcsx2Paths, base_ini: Option<&Ini>) -> ScanReport {
    let mut report = ScanReport::default();
    let findings = &mut report.discovery.findings;
    if !paths.ini_found {
        findings.push(Finding::new(Severity::Info, "pcsx2.no_settings_file", "PCSX2.ini not found; using PCSX2 defaults").at(&paths.ini_path));
    }
    let (slots, refs) = slot_references(paths, base_ini, findings);
    report.slots = slots;

    let mc = &paths.memcards_dir;
    let mut candidates: BTreeMap<String, PathBuf> = BTreeMap::new();
    match fs::read_dir(mc) {
        Ok(rd) => {
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                let ext = ext_lower(&p);
                if p.is_dir() {
                    if name == ".rgs-staging" {
                        if fs::read_dir(&p).map(|mut d| d.next().is_some()).unwrap_or(false) {
                            findings.push(
                                Finding::new(
                                    Severity::Warning,
                                    "rgs.interrupted_restore",
                                    "an interrupted RetroGameSync restore left data here; run `rgs recover`",
                                )
                                .at(&p),
                            );
                        }
                    } else if p.join(SUPERBLOCK).is_file() {
                        candidates.insert(name, p);
                    }
                } else if matches!(ext.as_deref(), Some("binx") | Some("mc2x")) {
                    // PCSX2 names the temp file `<card>` + "x" (`MemoryCardFile.cpp:300`, `:363`) [V].
                    let original = name[..name.len() - 1].to_string();
                    findings.push(
                        Finding::new(
                            Severity::Error,
                            "pcsx2.orphan_temp_card",
                            format!(
                                "Crash leftover '{name}' found. It may hold data newer than '{original}', and PCSX2 overwrites it at its next start \
                                 (Phase 0 T5c). `rgs snapshot`/`launch`/`watch` back it up; then decide with `rgs orphan --card {original}`."
                            ),
                        )
                        .at(&p),
                    );
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    report.discovery.units.push(SaveUnit {
                        adapter: ADAPTER_ID.into(),
                        card_id: original,
                        unit_key: name.clone(),
                        kind: UnitKind::CrashLeftover,
                        root: mc.to_path_buf(),
                        files: vec![UnitFile { rel_path: name.clone(), size }],
                        game_hint: None,
                    });
                } else if ext.as_deref().is_some_and(|x| CARD_EXTS.contains(&x)) {
                    candidates.insert(name, p);
                }
            }
        }
        Err(e) => {
            findings.push(Finding::new(Severity::Warning, "pcsx2.memcards_unreadable", e.to_string()).at(mc));
        }
    }
    // Cards referenced by slots but stored in subfolders or with unusual extensions.
    for (name, labels) in &refs {
        let p = mc.join(name);
        if !candidates.contains_key(name) {
            if p.exists() {
                candidates.insert(name.clone(), p);
            } else {
                findings.push(Finding::new(
                    Severity::Info,
                    "pcsx2.referenced_card_missing",
                    format!("'{name}' is configured for {} but does not exist yet (PCSX2 creates it on first use)", labels.join(", ")),
                ));
            }
        }
    }

    for (card_id, path) in candidates {
        let referenced_by = refs.get(&card_id).cloned().unwrap_or_default();
        if path.is_dir() {
            scan_folder_card(&card_id, &path, referenced_by, &mut report);
        } else {
            scan_image_card(mc, &card_id, &path, referenced_by, &mut report);
        }
    }
    report
}

fn scan_image_card(mc: &Path, card_id: &str, path: &Path, referenced_by: Vec<String>, report: &mut ScanReport) {
    let findings = &mut report.discovery.findings;
    let size = match fs::metadata(path) {
        Ok(m) => m.len(),
        Err(e) => {
            findings.push(Finding::new(Severity::Warning, "pcsx2.card_unreadable", e.to_string()).at(path));
            return;
        }
    };
    let layout = format::layout_from_size(size);
    let no_ecc = matches!(ext_lower(path).as_deref(), Some("bin") | Some("mc2"));
    let head = read_head(path, 32).unwrap_or_default();
    let formatted = format::image_is_formatted(layout, &head);
    if layout == ImageLayout::Unknown {
        findings.push(Finding::new(Severity::Warning, "pcsx2.unknown_card_size", format!("{size} bytes is not a known memory card size")).at(path));
    }
    if no_ecc && matches!(layout, ImageLayout::Ps2Ecc { .. }) {
        findings.push(Finding::new(Severity::Warning, "pcsx2.layout_extension_mismatch", "file has a with-ECC size but a no-ECC extension").at(path));
    }
    if !formatted {
        findings.push(Finding::new(Severity::Info, "pcsx2.card_unformatted", "card is not formatted").at(path));
    }
    let kind = if no_ecc { CardKind::NoEcc } else { CardKind::Raw };
    report.cards.push(CardInfo { card_id: card_id.to_string(), path: path.to_path_buf(), kind, layout: Some(layout), formatted, referenced_by });
    report.discovery.units.push(SaveUnit {
        adapter: ADAPTER_ID.into(),
        card_id: card_id.to_string(),
        unit_key: card_id.to_string(),
        kind: if no_ecc { UnitKind::NoEccImage } else { UnitKind::RawImage },
        root: mc.to_path_buf(),
        files: vec![UnitFile { rel_path: card_id.to_string(), size }],
        game_hint: None,
    });
}

fn scan_folder_card(card_id: &str, path: &Path, referenced_by: Vec<String>, report: &mut ScanReport) {
    let findings = &mut report.discovery.findings;
    let sb_path = path.join(SUPERBLOCK);
    let sb = fs::read(&sb_path).unwrap_or_default();
    let formatted = format::folder_superblock_is_formatted(&sb);
    if !sb.is_empty() && sb.len() as u64 != format::FOLDER_SUPERBLOCK_SIZE {
        findings.push(Finding::new(Severity::Warning, "pcsx2.superblock_size", format!("_pcsx2_superblock is {} bytes, expected 8192", sb.len())).at(&sb_path));
    }
    if !formatted {
        findings.push(Finding::new(Severity::Info, "pcsx2.card_unformatted", "folder card is not formatted").at(path));
    }
    report.cards.push(CardInfo { card_id: card_id.to_string(), path: path.to_path_buf(), kind: CardKind::Folder, layout: None, formatted, referenced_by });
    report.discovery.units.push(SaveUnit {
        adapter: ADAPTER_ID.into(),
        card_id: card_id.to_string(),
        unit_key: CARD_META_KEY.into(),
        kind: UnitKind::FolderCardMeta,
        root: path.to_path_buf(),
        files: vec![UnitFile { rel_path: SUPERBLOCK.into(), size: sb.len() as u64 }],
        game_hint: None,
    });

    let mut entries: Vec<_> = match fs::read_dir(path) {
        Ok(rd) => rd.flatten().collect(),
        Err(e) => {
            findings.push(Finding::new(Severity::Warning, "pcsx2.card_unreadable", e.to_string()).at(path));
            return;
        }
    };
    entries.sort_by_key(|e| e.file_name());
    let mut lower_names: HashMap<String, String> = HashMap::new();
    let mut payload_total = 0u64;
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        if !p.is_dir() {
            if name != SUPERBLOCK {
                findings.push(
                    Finding::new(Severity::Info, "pcsx2.root_file_ignored", format!("'{name}' in the card root is ignored by PCSX2 and not synced")).at(&p),
                );
            }
            continue;
        }
        if name.starts_with("_pcsx2_") {
            findings.push(Finding::new(Severity::Info, "pcsx2.internal_dir_ignored", format!("'{name}' is ignored by PCSX2 and not synced")).at(&p));
            continue;
        }
        if let Some(prev) = lower_names.insert(name.to_lowercase(), name.clone()) {
            findings.push(
                Finding::new(
                    Severity::Warning,
                    "pcsx2.case_collision",
                    format!("save directories '{prev}' and '{name}' differ only by case; they would collide on case-insensitive file systems"),
                )
                .at(&p),
            );
        }
        let mut files = Vec::new();
        if let Err(err) = list_files(&p, &p, &mut files) {
            findings.push(Finding::new(Severity::Error, "pcsx2.savedir_unreadable", err.to_string()).at(&p));
            continue;
        }
        let mut unit_files = Vec::new();
        let mut has_index = false;
        for (rel, size) in files {
            let leaf = rel.rsplit('/').next().unwrap_or(&rel);
            if is_tombstone(leaf) {
                findings.push(Finding::new(Severity::Info, "pcsx2.tombstone", format!("'{rel}' is a PCSX2 deletion marker; not synced")).at(p.join(&rel)));
                continue;
            }
            if is_invalid_backup(leaf) {
                findings.push(
                    Finding::new(Severity::Warning, "pcsx2.index_rebuilt", format!("'{rel}' shows PCSX2 had to rebuild an invalid index; check this save"))
                        .at(p.join(&rel)),
                );
                continue;
            }
            if rel == "_pcsx2_index" {
                has_index = true;
            }
            if !leaf.starts_with("_pcsx2_") && !rel.starts_with("_pcsx2_meta/") {
                payload_total += size;
            }
            unit_files.push(UnitFile { rel_path: format!("{name}/{rel}"), size });
        }
        if !has_index && !unit_files.is_empty() {
            findings.push(
                Finding::new(Severity::Info, "pcsx2.index_missing", "no _pcsx2_index: file order and PS2 dates come from host metadata (Phase 0 T8b)").at(&p),
            );
        }
        report.discovery.units.push(SaveUnit {
            adapter: ADAPTER_ID.into(),
            card_id: card_id.to_string(),
            unit_key: name.clone(),
            kind: UnitKind::FolderSaveDir,
            root: path.to_path_buf(),
            files: unit_files,
            game_hint: format::serial_from_save_dir(&name),
        });
    }
    if payload_total > FOLDER_CARD_CAPACITY {
        findings.push(
            Finding::new(
                Severity::Warning,
                "pcsx2.folder_card_over_capacity",
                format!("save data totals {payload_total} bytes (> ~{FOLDER_CARD_CAPACITY}); PCSX2 may silently hide some saves (\"Memory Card is full\")"),
            )
            .at(path),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{resolve_paths, DataRootSource};

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("rgs-discover-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(p.join("memcards")).unwrap();
            fs::create_dir_all(p.join("inis")).unwrap();
            TempRoot(p)
        }
        fn mc(&self) -> PathBuf {
            self.0.join("memcards")
        }
        fn scan(&self) -> ScanReport {
            let (paths, ini) = resolve_paths(self.0.clone(), DataRootSource::Explicit).unwrap();
            scan(&paths, ini.as_ref())
        }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn codes(r: &ScanReport) -> Vec<&'static str> {
        r.discovery.findings.iter().map(|f| f.code).collect()
    }

    fn formatted_superblock() -> Vec<u8> {
        let mut sb = vec![0u8; 8192];
        sb[0x16] = 0x6F;
        sb
    }

    #[test]
    fn raw_card_is_one_unit_and_slot_annotated() {
        let t = TempRoot::new("raw");
        let mut img = vec![0u8; 8_650_752];
        img[..format::PS2_MAGIC.len()].copy_from_slice(format::PS2_MAGIC);
        fs::write(t.mc().join("Mcd001.ps2"), &img).unwrap();
        let r = t.scan();
        assert_eq!(r.cards.len(), 1);
        assert!(r.cards[0].formatted);
        assert_eq!(r.cards[0].referenced_by, vec!["Slot 1".to_string()]);
        assert_eq!(r.discovery.units.len(), 1);
        assert_eq!(r.discovery.units[0].kind, UnitKind::RawImage);
        assert!(codes(&r).contains(&"pcsx2.referenced_card_missing")); // Mcd002.ps2
        assert!(!r.discovery.has_blocking_findings());
    }

    #[test]
    fn orphan_temp_card_blocks() {
        // Phase 0 T5c [R]: a crash leaves <name>.binx, which PCSX2 overwrites at the next start.
        let t = TempRoot::new("orphan");
        fs::write(t.mc().join("Card.bin"), vec![0u8; 8_388_608]).unwrap();
        fs::write(t.mc().join("Card.binx"), vec![0u8; 8_650_752]).unwrap();
        let r = t.scan();
        assert!(codes(&r).contains(&"pcsx2.orphan_temp_card"));
        assert!(r.discovery.has_blocking_findings());
        // The orphan is not a card, but a recovery unit of its card so that it gets backed up.
        assert!(r.cards.iter().all(|c| !c.card_id.ends_with('x')));
        let kinds: Vec<UnitKind> = r.discovery.units.iter().map(|u| u.kind).collect();
        assert!(kinds.contains(&UnitKind::NoEccImage));
        let orphan = r.discovery.units.iter().find(|u| u.kind == UnitKind::CrashLeftover).unwrap();
        assert_eq!((orphan.card_id.as_str(), orphan.unit_key.as_str()), ("Card.bin", "Card.binx"));
        assert_eq!(orphan.files[0].size, 8_650_752);
    }

    #[test]
    fn folder_card_units_exclude_tombstones_and_backups() {
        let t = TempRoot::new("folder");
        let card = t.mc().join("Folder.ps2");
        let save = card.join("BESLES-52831syberia2");
        fs::create_dir_all(save.join("_pcsx2_meta")).unwrap();
        fs::write(card.join(SUPERBLOCK), formatted_superblock()).unwrap();
        fs::write(save.join("icon.sys"), b"x").unwrap();
        fs::write(save.join("_pcsx2_index"), b"{}").unwrap();
        fs::write(save.join("_pcsx2_meta").join("icon.sys"), b"m").unwrap();
        fs::write(save.join("_pcsx2_deleted_old"), b"").unwrap();
        fs::write(save.join("_pcsx2_index.invalid.bak"), b"").unwrap();
        fs::write(card.join("stray.txt"), b"").unwrap();
        let r = t.scan();
        assert_eq!(r.cards[0].kind, CardKind::Folder);
        let units = &r.discovery.units;
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].kind, UnitKind::FolderCardMeta);
        let s = &units[1];
        assert_eq!(s.unit_key, "BESLES-52831syberia2");
        assert_eq!(s.game_hint.as_deref(), Some("SLES-52831"));
        let files: Vec<&str> = s.files.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(files, ["BESLES-52831syberia2/_pcsx2_index", "BESLES-52831syberia2/_pcsx2_meta/icon.sys", "BESLES-52831syberia2/icon.sys"]);
        let c = codes(&r);
        assert!(c.contains(&"pcsx2.tombstone"));
        assert!(c.contains(&"pcsx2.index_rebuilt"));
        assert!(c.contains(&"pcsx2.root_file_ignored"));
    }

    #[test]
    fn unformatted_folder_card_and_missing_index() {
        let t = TempRoot::new("unfmt");
        let card = t.mc().join("New.ps2");
        fs::create_dir_all(card.join("BASLUS-20946")).unwrap();
        fs::write(card.join(SUPERBLOCK), b"").unwrap();
        fs::write(card.join("BASLUS-20946").join("data"), b"d").unwrap();
        let r = t.scan();
        assert!(!r.cards[0].formatted);
        let c = codes(&r);
        assert!(c.contains(&"pcsx2.card_unformatted"));
        assert!(c.contains(&"pcsx2.index_missing"));
    }

    #[test]
    fn per_game_slot_override_is_reported() {
        let t = TempRoot::new("gamecfg");
        fs::create_dir_all(t.0.join("gamesettings")).unwrap();
        fs::write(t.0.join("gamesettings").join("SLES-52831_14B75414.ini"), "[MemoryCards]\nSlot1_Filename = Game.ps2\n").unwrap();
        fs::write(t.mc().join("Game.ps2"), vec![0u8; 8_650_752]).unwrap();
        let r = t.scan();
        let card = r.cards.iter().find(|c| c.card_id == "Game.ps2").unwrap();
        assert_eq!(card.referenced_by, vec!["Slot 1 (game settings SLES-52831_14B75414.ini)".to_string()]);
    }

    #[test]
    fn unknown_size_warns() {
        let t = TempRoot::new("size");
        fs::write(t.mc().join("odd.mcd"), vec![0u8; 1000]).unwrap();
        assert!(codes(&t.scan()).contains(&"pcsx2.unknown_card_size"));
    }
}
