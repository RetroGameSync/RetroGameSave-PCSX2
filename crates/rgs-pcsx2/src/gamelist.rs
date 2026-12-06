// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read-only reader for PCSX2's game list cache (`<cache>/gamelist.cache`), used to find the disc
//! image that belongs to a save's serial. Independent reimplementation of the documented layout;
//! the file is never written.
//!
//! Layout [V] (`pcsx2/GameList.cpp`: `LoadEntriesFromCache` :507-554, `WriteEntryToCache` :620-640,
//! `ReadString` :458-469; constants :39-40): little-endian `u32` signature `0x45434C47` and
//! `u32` version (34 in PCSX2 2.8.x), then entries until end of file:
//! `path, serial, title, title_sort, title_en` (each `u32` length + bytes), `u8 type`,
//! `u8 region`, `u64 total_size`, `u64 last_modified_time`, `u32 crc`, `u8 compatibility`.
//! Entry type 0 = PS2 disc (`GameList.h` `EntryType` :26-33). A later entry for the same path
//! replaces an earlier one (`LoadEntriesFromCache`).
//!
//! The cache is PCSX2's own index of the user's game folders, so it already maps CHD/ISO/CSO files
//! to serials without RetroGameSync opening any disc image.

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const CACHE_SIGNATURE: u32 = 0x4543_4C47;
pub const SUPPORTED_VERSION: u32 = 34;
pub const TYPE_PS2_DISC: u8 = 0;
/// Upper bound for one string; protects against reading garbage as a huge length.
const MAX_STRING: u32 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameEntry {
    pub path: PathBuf,
    pub serial: String,
    pub title: String,
    pub entry_type: u8,
    pub crc: u32,
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.b.len()).ok_or("truncated game list cache")?;
        let s = &self.b[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.u32()?;
        if n > MAX_STRING {
            return Err("invalid string length in game list cache".into());
        }
        Ok(String::from_utf8_lossy(self.take(n as usize)?).into_owned())
    }
}

/// Parses the cache. Unknown versions are refused rather than guessed.
pub fn parse(bytes: &[u8]) -> Result<Vec<GameEntry>, String> {
    let mut r = Reader { b: bytes, pos: 0 };
    if r.u32()? != CACHE_SIGNATURE {
        return Err("not a PCSX2 game list cache".into());
    }
    let version = r.u32()?;
    if version != SUPPORTED_VERSION {
        return Err(format!("unsupported game list cache version {version} (supported: {SUPPORTED_VERSION})"));
    }
    let mut by_path: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<GameEntry> = Vec::new();
    while r.pos < bytes.len() {
        let path = r.string()?;
        let serial = r.string()?;
        let title = r.string()?;
        let _title_sort = r.string()?;
        let _title_en = r.string()?;
        let entry_type = r.u8()?;
        let _region = r.u8()?;
        let _total_size = r.u64()?;
        let _mtime = r.u64()?;
        let crc = r.u32()?;
        let _compat = r.u8()?;
        let e = GameEntry { path: PathBuf::from(&path), serial, title, entry_type, crc };
        match by_path.get(&path) {
            Some(&i) => out[i] = e,
            None => {
                by_path.insert(path, out.len());
                out.push(e);
            }
        }
    }
    Ok(out)
}

/// Reads `<cache_dir>/gamelist.cache`. `Ok(None)` if PCSX2 has not created one.
pub fn load(cache_dir: &Path) -> Result<Option<Vec<GameEntry>>, String> {
    let p = cache_dir.join("gamelist.cache");
    match std::fs::read(&p) {
        Ok(b) => parse(&b).map(Some).map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// PS2 disc images for a serial whose file still exists (case-insensitive serial match).
pub fn find_by_serial<'a>(entries: &'a [GameEntry], serial: &str) -> Vec<&'a GameEntry> {
    entries.iter().filter(|e| e.entry_type == TYPE_PS2_DISC && e.serial.eq_ignore_ascii_case(serial) && e.path.is_file()).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn s(out: &mut Vec<u8>, v: &str) {
        out.extend((v.len() as u32).to_le_bytes());
        out.extend(v.as_bytes());
    }

    /// Builds a cache file the way `WriteEntryToCache` does.
    pub(crate) fn build(entries: &[(&str, &str, &str, u8)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(CACHE_SIGNATURE.to_le_bytes());
        out.extend(SUPPORTED_VERSION.to_le_bytes());
        for (path, serial, title, ty) in entries {
            s(&mut out, path);
            s(&mut out, serial);
            s(&mut out, title);
            s(&mut out, title);
            s(&mut out, "");
            out.push(*ty);
            out.push(5);
            out.extend(123u64.to_le_bytes());
            out.extend(456u64.to_le_bytes());
            out.extend(0xABCD_1234u32.to_le_bytes());
            out.push(3);
        }
        out
    }

    #[test]
    fn parses_entries_and_later_entry_wins() {
        let b = build(&[("D:/a.chd", "SLES-52831", "Old", 0), ("D:/b.iso", "SLUS-1", "B", 0), ("D:/a.chd", "SLES-52831", "Syberia II", 0)]);
        let e = parse(&b).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].title, "Syberia II");
        assert_eq!(e[0].crc, 0xABCD_1234);
        assert_eq!(e[1].serial, "SLUS-1");
    }

    #[test]
    fn refuses_wrong_signature_version_and_truncation() {
        let mut b = build(&[("p", "S", "T", 0)]);
        assert!(parse(&b[..b.len() - 1]).is_err());
        b[4] = 33;
        assert!(parse(&b).unwrap_err().contains("version 33"));
        b[0] = 0;
        assert!(parse(&b).is_err());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn refuses_absurd_string_length() {
        let mut b = Vec::new();
        b.extend(CACHE_SIGNATURE.to_le_bytes());
        b.extend(SUPPORTED_VERSION.to_le_bytes());
        b.extend(u32::MAX.to_le_bytes());
        assert!(parse(&b).is_err());
    }

    #[test]
    fn find_requires_ps2_disc_and_existing_file() {
        let dir = std::env::temp_dir().join(format!("rgs-gamelist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let game = dir.join("game.chd");
        std::fs::write(&game, b"x").unwrap();
        let g = game.to_string_lossy().into_owned();
        let missing = dir.join("gone.iso").to_string_lossy().into_owned();
        let entries =
            parse(&build(&[(&g, "SLES-52831", "T", 0), (&missing, "SLES-52831", "T", 0), (&g, "SLES-52831", "T", 0), ("x.elf", "SLES-52831", "E", 2)]))
                .unwrap();
        let found = find_by_serial(&entries, "sles-52831");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, game);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
