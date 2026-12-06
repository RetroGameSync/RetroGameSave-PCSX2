// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read-only reader for the PS2 memory card file system inside raw card images.
//!
//! Independent reimplementation from the on-card layout, cross-checked against PCSX2's
//! definitions (no code copied):
//! - superblock fields and offsets: `MemoryCardFolder.h:19-38` (`superblock`) [V]
//! - directory entry layout (512 bytes: mode, length, created, cluster, dirEntry, modified, attr,
//!   name at 0x40): `MemoryCardFolder.h:72-124` [V]
//! - addressing: data clusters are numbered relative to `alloc_offset`; `ifc_list` holds absolute
//!   cluster numbers of indirect-FAT clusters, which hold absolute FAT cluster numbers; a FAT entry
//!   has bit 31 = in use and `0x7FFFFFFF` (masked) = end of chain
//!   (`MemoryCardFolder.cpp:725-778`, `:1607-1608`) [V]
//! - raw images store 528 bytes per 512-byte page (16 bytes ECC/spare) (`MemoryCardFile.cpp:124-152`) [V]
//!
//! The reader never panics on malformed input: every access is bounds-checked and chains are
//! limited to the card size.

use crate::format::{self, ImageLayout};
use serde::Serialize;

const ENTRY_SIZE: usize = 512;
const MODE_FILE: u32 = 0x0010;
const MODE_DIR: u32 = 0x0020;
const MODE_USED: u32 = 0x8000;
const FAT_IN_USE: u32 = 0x8000_0000;
const FAT_NEXT_MASK: u32 = 0x7FFF_FFFF;
const FAT_END: u32 = 0x7FFF_FFFF;

/// Timestamp as stored on the card (PS2 system time, usually Japan time, UTC+9) [I].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct PsTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl PsTime {
    fn parse(b: &[u8]) -> Option<Self> {
        let t = PsTime { second: b[1], minute: b[2], hour: b[3], day: b[4], month: b[5], year: u16::from_le_bytes([b[6], b[7]]) };
        (t.month >= 1 && t.month <= 12 && t.day >= 1 && t.day <= 31 && t.year > 0).then_some(t)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct McFile {
    pub name: String,
    pub size: u64,
}

/// One top-level directory on the card (a save) or a top-level file.
#[derive(Debug, Clone, Serialize)]
pub struct McSave {
    pub name: String,
    pub is_dir: bool,
    pub created: Option<PsTime>,
    pub modified: Option<PsTime>,
    pub files: Vec<McFile>,
    pub total_size: u64,
    /// Raw contents of `icon.sys`, if the save has one (PS2 saves do).
    #[serde(skip)]
    pub icon_sys: Option<Vec<u8>>,
}

struct Card<'a> {
    img: &'a [u8],
    raw_page: usize,
    page_len: usize,
    ppc: usize,
    clusters: u32,
    alloc_offset: u32,
    ifc: [u32; 32],
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn u16_at(b: &[u8], off: usize) -> Option<u16> {
    b.get(off..off + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

impl<'a> Card<'a> {
    fn open(img: &'a [u8]) -> Result<Self, String> {
        let raw_page = match format::layout_from_size(img.len() as u64) {
            ImageLayout::Ps2Ecc { .. } => 528,
            ImageLayout::Ps2NoEcc { .. } => 512,
            ImageLayout::Ps1 => return Err("PS1 cards are not supported yet".into()),
            ImageLayout::Unknown => return Err("unknown card size".into()),
        };
        if !img.starts_with(format::PS2_MAGIC) {
            return Err("card is not formatted".into());
        }
        let page_len = u16_at(img, 0x28).ok_or("short superblock")? as usize;
        let ppc = u16_at(img, 0x2A).ok_or("short superblock")? as usize;
        if page_len != 512 || !(1..=16).contains(&ppc) {
            return Err(format!("unsupported geometry (page {page_len}, {ppc} pages per cluster)"));
        }
        let mut ifc = [0u32; 32];
        for (i, v) in ifc.iter_mut().enumerate() {
            *v = u32_at(img, 0x50 + 4 * i).ok_or("short superblock")?;
        }
        Ok(Card {
            img,
            raw_page,
            page_len,
            ppc,
            clusters: u32_at(img, 0x30).ok_or("short superblock")?,
            alloc_offset: u32_at(img, 0x34).ok_or("short superblock")?,
            ifc,
        })
    }

    fn cluster_size(&self) -> usize {
        self.page_len * self.ppc
    }

    /// Absolute cluster → bytes (ECC stripped).
    fn cluster(&self, abs: u32) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(self.cluster_size());
        for p in 0..self.ppc {
            let page = abs as usize * self.ppc + p;
            let start = page.checked_mul(self.raw_page).ok_or("cluster out of range")?;
            let data = self.img.get(start..start + self.page_len).ok_or_else(|| format!("cluster {abs} outside the image"))?;
            out.extend_from_slice(data);
        }
        Ok(out)
    }

    fn fat_entry(&self, rel: u32) -> Result<u32, String> {
        let per = (self.cluster_size() / 4) as u32;
        let fat_idx = rel / per;
        let ifc_idx = (fat_idx / per) as usize;
        let ifc_cluster = *self.ifc.get(ifc_idx).ok_or("FAT index out of range")?;
        let indirect = self.cluster(ifc_cluster)?;
        let fat_cluster = u32_at(&indirect, ((fat_idx % per) * 4) as usize).ok_or("bad indirect FAT")?;
        let fat = self.cluster(fat_cluster)?;
        u32_at(&fat, ((rel % per) * 4) as usize).ok_or_else(|| "bad FAT".into())
    }

    /// Reads a chain of data clusters (relative numbers) and returns up to `max_len` bytes.
    fn read_chain(&self, start_rel: u32, max_len: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut rel = start_rel;
        let mut seen = std::collections::HashSet::new();
        while out.len() < max_len {
            if !seen.insert(rel) || seen.len() as u32 > self.clusters.max(1) {
                return Err("cluster chain loops".into());
            }
            out.extend_from_slice(&self.cluster(self.alloc_offset.checked_add(rel).ok_or("cluster overflow")?)?);
            let e = self.fat_entry(rel)?;
            if e & FAT_IN_USE == 0 {
                return Err(format!("cluster {rel} is in a chain but marked free"));
            }
            let next = e & FAT_NEXT_MASK;
            if next == FAT_END {
                break;
            }
            rel = next;
        }
        if out.len() < max_len {
            return Err("chain shorter than the recorded length".into());
        }
        out.truncate(max_len);
        Ok(out)
    }

    fn read_dir(&self, start_rel: u32, count: u32) -> Result<Vec<Entry>, String> {
        if count > 4096 {
            return Err("implausible directory size".into());
        }
        let data = self.read_chain(start_rel, count as usize * ENTRY_SIZE)?;
        Ok(data.chunks_exact(ENTRY_SIZE).filter_map(Entry::parse).collect())
    }
}

struct Entry {
    mode: u32,
    length: u32,
    created: Option<PsTime>,
    cluster: u32,
    modified: Option<PsTime>,
    name: String,
}

impl Entry {
    fn parse(b: &[u8]) -> Option<Self> {
        let mode = u32_at(b, 0)?;
        if mode == 0xFFFF_FFFF || mode & MODE_USED == 0 {
            return None;
        }
        let raw_name = &b[0x40..0x60];
        let end = raw_name.iter().position(|&c| c == 0).unwrap_or(raw_name.len());
        Some(Entry {
            mode,
            length: u32_at(b, 4)?,
            created: PsTime::parse(&b[8..16]),
            cluster: u32_at(b, 0x10)?,
            modified: PsTime::parse(&b[0x18..0x20]),
            name: String::from_utf8_lossy(&raw_name[..end]).into_owned(),
        })
    }
    fn is_dot(&self) -> bool {
        self.name == "." || self.name == ".."
    }
}

/// Lists the saves (top-level entries) of a formatted PS2 card image.
pub fn list_saves(img: &[u8]) -> Result<Vec<McSave>, String> {
    let card = Card::open(img)?;
    let root_rel = u32_at(img, 0x3C).ok_or("short superblock")?;
    // The root directory's own "." entry (first entry) holds the number of entries.
    let first = card.read_chain(root_rel, ENTRY_SIZE)?;
    let root_count = Entry::parse(&first).map(|e| e.length).ok_or("root directory is invalid")?;
    let mut saves = Vec::new();
    for e in card.read_dir(root_rel, root_count)?.into_iter().filter(|e| !e.is_dot()) {
        if e.mode & MODE_DIR != 0 {
            let mut files = Vec::new();
            let mut icon_sys = None;
            for f in card.read_dir(e.cluster, e.length)?.into_iter().filter(|f| !f.is_dot()) {
                if f.mode & MODE_FILE != 0 {
                    if f.name.eq_ignore_ascii_case("icon.sys") && f.length > 0 && f.length <= 64 * 1024 {
                        icon_sys = card.read_chain(f.cluster, f.length as usize).ok();
                    }
                    files.push(McFile { name: f.name, size: f.length as u64 });
                }
            }
            let total_size = files.iter().map(|f| f.size).sum();
            saves.push(McSave { name: e.name, is_dir: true, created: e.created, modified: e.modified, files, total_size, icon_sys });
        } else if e.mode & MODE_FILE != 0 {
            saves.push(McSave {
                name: e.name.clone(),
                is_dir: false,
                created: e.created,
                modified: e.modified,
                files: vec![McFile { name: e.name, size: e.length as u64 }],
                total_size: e.length as u64,
                icon_sys: None,
            });
        }
    }
    Ok(saves)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a small but structurally valid formatted 8 MB card (no-ECC layout), optionally
    /// converted to the raw ECC layout. Synthetic test data only.
    pub(crate) fn build_card(saves: &[(&str, &[(&str, &[u8])])], ecc: bool) -> Vec<u8> {
        const CS: usize = 1024;
        let mut img = vec![0xFFu8; 8 * 1024 * 1024];
        let alloc_offset = 41u32;
        let ifc_cluster = 8u32;
        let fat_cluster = 9u32;
        let mut next_free = 0u32;
        let mut fat: Vec<u32> = vec![0x7FFF_FFFF; 256];
        let mut write_cluster = |img: &mut Vec<u8>, rel: u32, data: &[u8]| {
            let off = (alloc_offset + rel) as usize * CS;
            img[off..off + CS].fill(0);
            img[off..off + data.len()].copy_from_slice(data);
        };
        let mut alloc = |n: usize, fat: &mut Vec<u32>| -> Vec<u32> {
            let v: Vec<u32> = (0..n.max(1)).map(|i| next_free + i as u32).collect();
            next_free += v.len() as u32;
            for w in v.windows(2) {
                fat[w[0] as usize] = w[1] | FAT_IN_USE;
            }
            fat[*v.last().unwrap() as usize] = FAT_END | FAT_IN_USE;
            v
        };
        let entry = |mode: u32, len: u32, cluster: u32, name: &str| {
            let mut e = vec![0u8; ENTRY_SIZE];
            e[0..4].copy_from_slice(&(mode | MODE_USED).to_le_bytes());
            e[4..8].copy_from_slice(&len.to_le_bytes());
            let t = [0u8, 30, 45, 21, 5, 12, 0xEA, 0x07]; // 2026-12-05 21:45:30
            e[8..16].copy_from_slice(&t);
            e[0x10..0x14].copy_from_slice(&cluster.to_le_bytes());
            e[0x18..0x20].copy_from_slice(&t);
            e[0x40..0x40 + name.len()].copy_from_slice(name.as_bytes());
            e
        };
        let write_chain = |img: &mut Vec<u8>, clusters: &[u32], data: &[u8], wc: &mut dyn FnMut(&mut Vec<u8>, u32, &[u8])| {
            for (i, c) in clusters.iter().enumerate() {
                let s = (i * CS).min(data.len());
                let e = ((i + 1) * CS).min(data.len());
                wc(img, *c, &data[s..e]);
            }
        };
        let root_entries = 2 + saves.len();
        let root = alloc((root_entries * ENTRY_SIZE).div_ceil(CS), &mut fat);
        let mut root_data = Vec::new();
        root_data.extend(entry(MODE_DIR, root_entries as u32, 0, "."));
        root_data.extend(entry(MODE_DIR, 0, 0, ".."));
        for (dir, files) in saves {
            let n = 2 + files.len();
            let dc = alloc((n * ENTRY_SIZE).div_ceil(CS), &mut fat);
            let mut dd = Vec::new();
            dd.extend(entry(MODE_DIR, 0, 0, "."));
            dd.extend(entry(MODE_DIR, 0, 0, ".."));
            for (fname, content) in *files {
                let fc = alloc(content.len().div_ceil(CS), &mut fat);
                write_chain(&mut img, &fc, content, &mut write_cluster);
                dd.extend(entry(MODE_FILE, content.len() as u32, fc[0], fname));
            }
            write_chain(&mut img, &dc, &dd, &mut write_cluster);
            root_data.extend(entry(MODE_DIR, n as u32, dc[0], dir));
        }
        write_chain(&mut img, &root, &root_data, &mut write_cluster);
        // Superblock.
        img[..CS].fill(0);
        img[..format::PS2_MAGIC.len()].copy_from_slice(format::PS2_MAGIC);
        img[0x28..0x2A].copy_from_slice(&512u16.to_le_bytes());
        img[0x2A..0x2C].copy_from_slice(&2u16.to_le_bytes());
        img[0x2C..0x2E].copy_from_slice(&16u16.to_le_bytes());
        img[0x30..0x34].copy_from_slice(&8192u32.to_le_bytes());
        img[0x34..0x38].copy_from_slice(&alloc_offset.to_le_bytes());
        img[0x38..0x3C].copy_from_slice(&8000u32.to_le_bytes());
        img[0x3C..0x40].copy_from_slice(&root[0].to_le_bytes());
        img[0x50..0x54].copy_from_slice(&ifc_cluster.to_le_bytes());
        // Indirect FAT → FAT cluster; FAT cluster → entries.
        let off = ifc_cluster as usize * CS;
        img[off..off + CS].fill(0xFF);
        img[off..off + 4].copy_from_slice(&fat_cluster.to_le_bytes());
        let off = fat_cluster as usize * CS;
        for (i, v) in fat.iter().enumerate() {
            img[off + 4 * i..off + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        if ecc {
            let mut out = Vec::with_capacity(img.len() / 512 * 528);
            for page in img.chunks(512) {
                out.extend_from_slice(page);
                out.extend_from_slice(&[0xEE; 16]);
            }
            return out;
        }
        img
    }

    #[test]
    fn lists_saves_in_both_layouts() {
        let big: Vec<u8> = (0..3000u32).map(|i| (i % 255) as u8).collect();
        let saves: &[(&str, &[(&str, &[u8])])] = &[
            ("BESLES-52831syberia2", &[("icon.sys", b"PS2D-test"), ("save000.sav", &big)]),
            ("BASLUS-20946", &[("data", b"x")]),
        ];
        for ecc in [false, true] {
            let img = build_card(saves, ecc);
            let s = list_saves(&img).unwrap();
            assert_eq!(s.len(), 2, "ecc={ecc}");
            assert_eq!(s[0].name, "BESLES-52831syberia2");
            assert!(s[0].is_dir);
            assert_eq!(s[0].files.len(), 2);
            assert_eq!(s[0].total_size, 9 + 3000);
            assert_eq!(s[0].icon_sys.as_deref(), Some(&b"PS2D-test"[..]));
            assert_eq!(s[0].modified, Some(PsTime { year: 2026, month: 12, day: 5, hour: 21, minute: 45, second: 30 }));
            assert_eq!(s[1].name, "BASLUS-20946");
        }
    }

    #[test]
    fn malformed_images_are_errors_not_panics() {
        assert!(list_saves(&[0u8; 100]).is_err());
        assert!(list_saves(&vec![0u8; 8 * 1024 * 1024]).is_err()); // unformatted
        let mut img = build_card(&[("A", &[("f", b"1")])], false);
        // Corrupt the root cluster pointer and the FAT.
        img[0x3C..0x40].copy_from_slice(&0x7FFF_0000u32.to_le_bytes());
        assert!(list_saves(&img).is_err());
        let mut img = build_card(&[("A", &[("f", b"1")])], false);
        let fat = 9 * 1024;
        for i in 0..256 {
            img[fat + 4 * i..fat + 4 * i + 4].copy_from_slice(&(FAT_IN_USE | 0).to_le_bytes()); // self-loop
        }
        assert!(list_saves(&img).is_err());
    }
}
