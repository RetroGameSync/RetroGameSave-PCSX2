// SPDX-License-Identifier: AGPL-3.0-or-later
//! Validation of staged units before they are activated (plan §4.4 "verify before activation").
//!
//! `Error` findings block activation. Rules follow the format facts in [`crate::format`].

use crate::format::{self, ImageLayout};
use rgs_adapter_api::{Finding, SaveUnit, Severity, UnitKind};
use std::fs;
use std::path::{Path, PathBuf};

/// Staging base for restores: inside the memcards folder (same volume as every card), with a
/// name PCSX2 never lists as a card (card listing requires a card extension,
/// `MemoryCardFile.cpp:950-953` [V]). Never inside a folder card, where any directory not
/// starting with `_pcsx2_` would be loaded as a save (`MemoryCardFolder.cpp:650` [V]).
pub fn staging_dir(memcards_dir: &Path) -> PathBuf {
    memcards_dir.join(".rgs-staging")
}

fn file(unit: &SaveUnit, i: usize) -> PathBuf {
    unit.root.join(unit.files[i].rel_path.split('/').collect::<PathBuf>())
}

pub fn validate_staged(unit: &SaveUnit) -> Vec<Finding> {
    let mut out = Vec::new();
    let err = |code: &'static str, msg: String| Finding::new(Severity::Error, code, msg).at(&unit.root);
    match unit.kind {
        UnitKind::RawImage | UnitKind::NoEccImage => {
            if unit.files.len() != 1 {
                out.push(err("pcsx2.staged.file_count", format!("an image unit must have exactly one file, has {}", unit.files.len())));
                return out;
            }
            let p = file(unit, 0);
            let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(u64::MAX);
            let layout = format::layout_from_size(size);
            match (unit.kind, layout) {
                (_, ImageLayout::Unknown) => out.push(err("pcsx2.staged.size", format!("{size} bytes is not a memory card size"))),
                (UnitKind::NoEccImage, ImageLayout::Ps2Ecc { .. }) => out.push(err("pcsx2.staged.layout", "no-ECC card with an ECC-sized image".into())),
                (UnitKind::RawImage, ImageLayout::Ps2NoEcc { .. }) => {
                    out.push(err("pcsx2.staged.layout", "raw card (.ps2) with a no-ECC-sized image".into()))
                }
                _ => {}
            }
            let head = fs::read(&p).map(|d| d.into_iter().take(32).collect::<Vec<u8>>()).unwrap_or_default();
            if layout != ImageLayout::Unknown && !format::image_is_formatted(layout, &head) {
                out.push(Finding::new(Severity::Warning, "pcsx2.staged.unformatted", "restoring an unformatted card").at(&p));
            }
        }
        UnitKind::CrashLeftover => {
            out.push(err("pcsx2.staged.crash_leftover", "crash leftovers are never restored in place; use `rgs orphan` or `rgs export`".into()));
        }
        UnitKind::FolderCardMeta => {
            if unit.files.len() != 1 || !unit.files[0].rel_path.eq_ignore_ascii_case("_pcsx2_superblock") {
                out.push(err("pcsx2.staged.superblock", "card metadata unit must be exactly _pcsx2_superblock".into()));
                return out;
            }
            let sb = fs::read(file(unit, 0)).unwrap_or_default();
            if !(sb.is_empty() || sb.len() as u64 == format::FOLDER_SUPERBLOCK_SIZE) {
                out.push(err("pcsx2.staged.superblock", format!("_pcsx2_superblock is {} bytes, expected 0 or 8192", sb.len())));
            } else if !format::folder_superblock_is_formatted(&sb) {
                out.push(Finding::new(Severity::Warning, "pcsx2.staged.unformatted", "restoring an unformatted folder card superblock").at(&unit.root));
            }
        }
        UnitKind::FolderSaveDir => {
            if unit.unit_key.starts_with("_pcsx2_") || unit.unit_key.starts_with('.') {
                out.push(err("pcsx2.staged.savedir_name", format!("'{}' is not a valid save directory name", unit.unit_key)));
            }
            for f in &unit.files {
                let leaf = f.rel_path.rsplit('/').next().unwrap_or("");
                if leaf.starts_with("_pcsx2_deleted_") || leaf.ends_with(".invalid.bak") {
                    out.push(err("pcsx2.staged.artifact", format!("'{}' must not be restored", f.rel_path)));
                }
            }
            if unit.files.is_empty() {
                out.push(err("pcsx2.staged.empty", "save directory has no files".into()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgs_adapter_api::UnitFile;

    fn unit(dir: &Path, kind: UnitKind, key: &str, files: &[(&str, Vec<u8>)]) -> SaveUnit {
        for (p, d) in files {
            let f = dir.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, d).unwrap();
        }
        SaveUnit {
            adapter: "pcsx2".into(),
            card_id: "c".into(),
            unit_key: key.into(),
            kind,
            root: dir.to_path_buf(),
            files: files.iter().map(|(p, d)| UnitFile { rel_path: p.to_string(), size: d.len() as u64 }).collect(),
            game_hint: None,
        }
    }

    fn errors(f: &[Finding]) -> usize {
        f.iter().filter(|x| x.severity == Severity::Error).count()
    }

    #[test]
    fn rules() {
        let dir = std::env::temp_dir().join(format!("rgs-validate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut img = vec![0u8; 8_650_752];
        img[..format::PS2_MAGIC.len()].copy_from_slice(format::PS2_MAGIC);
        assert_eq!(errors(&validate_staged(&unit(&dir.join("a"), UnitKind::RawImage, "C.ps2", &[("C.ps2", img)]))), 0);
        assert_eq!(errors(&validate_staged(&unit(&dir.join("b"), UnitKind::RawImage, "C.ps2", &[("C.ps2", vec![0; 1000])]))), 1);
        assert_eq!(errors(&validate_staged(&unit(&dir.join("c"), UnitKind::RawImage, "C.ps2", &[("C.ps2", vec![0; 8_388_608])]))), 1);
        let mut sb = vec![0u8; 8192];
        sb[0x16] = 0x6F;
        assert_eq!(errors(&validate_staged(&unit(&dir.join("d"), UnitKind::FolderCardMeta, "_card", &[("_pcsx2_superblock", sb)]))), 0);
        assert_eq!(errors(&validate_staged(&unit(&dir.join("e"), UnitKind::FolderCardMeta, "_card", &[("_pcsx2_superblock", vec![0; 100])]))), 1);
        assert_eq!(errors(&validate_staged(&unit(&dir.join("f"), UnitKind::FolderSaveDir, "BESLES-1", &[("BESLES-1/data", vec![1])]))), 0);
        assert_eq!(errors(&validate_staged(&unit(&dir.join("g"), UnitKind::FolderSaveDir, "BESLES-1", &[("BESLES-1/_pcsx2_deleted_x", vec![])]))), 1);
        let _ = fs::remove_dir_all(&dir);
        assert!(staging_dir(Path::new("m")).ends_with(".rgs-staging"));
    }
}
