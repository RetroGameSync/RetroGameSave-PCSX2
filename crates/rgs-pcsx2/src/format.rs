// SPDX-License-Identifier: AGPL-3.0-or-later
//! PS2/PS1 memory card format facts used for validation.
//!
//! These are independent reimplementations of publicly documented format properties,
//! cross-checked against the PCSX2 analysis (architecture-proposal §2.1) and Phase 0:
//! - raw PS2 card: n × 1,081,344 bytes (528-byte pages incl. 16 ECC bytes), n ∈ {8,16,32,64}
//! - no-ECC PS2 card: n × 1,048,576 bytes
//! - PS1 card: 131,072 bytes
//! - formatted PS2 card starts with the ASCII magic "Sony PS2 Memory Card Format"
//! - formatted PS1 card starts with "MC"
//! - PCSX2 folder card: `_pcsx2_superblock` is one 8 KiB block; "formatted" iff byte 0x16 == 0x6F
//!   (`FolderMemoryCard::IsFormatted`) [V], [R] Phase 0 (0 bytes before / 8192 bytes after format).

use serde::Serialize;

pub const PS2_MB_WITH_ECC: u64 = 1024 * 528 * 2; // 1,081,344
pub const PS2_MB_NO_ECC: u64 = 1024 * 1024;
pub const PS1_CARD_SIZE: u64 = 128 * 1024;
pub const PS2_MAGIC: &[u8] = b"Sony PS2 Memory Card Format";
pub const PS1_MAGIC: &[u8] = b"MC";
pub const FOLDER_SUPERBLOCK_SIZE: u64 = 8192;
pub const FOLDER_FORMATTED_OFFSET: usize = 0x16;
pub const FOLDER_FORMATTED_VALUE: u8 = 0x6F;
/// Offset of PCSX2's own running checksum inside raw PS2 images (`m_chkaddr`), 8 bytes.
pub const PCSX2_CHECKSUM_OFFSET: u64 = 0x210;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageLayout {
    Ps2Ecc { megabytes: u8 },
    Ps2NoEcc { megabytes: u8 },
    Ps1,
    Unknown,
}

pub fn layout_from_size(size: u64) -> ImageLayout {
    for mb in [8u8, 16, 32, 64] {
        if size == mb as u64 * PS2_MB_WITH_ECC {
            return ImageLayout::Ps2Ecc { megabytes: mb };
        }
        if size == mb as u64 * PS2_MB_NO_ECC {
            return ImageLayout::Ps2NoEcc { megabytes: mb };
        }
    }
    if size == PS1_CARD_SIZE {
        return ImageLayout::Ps1;
    }
    ImageLayout::Unknown
}

/// Whether the first bytes of an image indicate a formatted card of the given layout.
pub fn image_is_formatted(layout: ImageLayout, head: &[u8]) -> bool {
    match layout {
        ImageLayout::Ps1 => head.starts_with(PS1_MAGIC),
        ImageLayout::Ps2Ecc { .. } | ImageLayout::Ps2NoEcc { .. } => head.starts_with(PS2_MAGIC),
        ImageLayout::Unknown => head.starts_with(PS2_MAGIC) || head.starts_with(PS1_MAGIC),
    }
}

pub fn folder_superblock_is_formatted(superblock: &[u8]) -> bool {
    superblock.len() > FOLDER_FORMATTED_OFFSET && superblock[FOLDER_FORMATTED_OFFSET] == FOLDER_FORMATTED_VALUE
}

/// True if two raw PS2 images differ **only** inside PCSX2's 8-byte checksum at `0x210`.
/// Diagnostic only (Phase 0 T2): such a change is still treated as a new version, because
/// no case has been observed where it happens without a data change [R].
pub fn differs_only_in_checksum(a: &[u8], b: &[u8]) -> bool {
    let (s, e) = (PCSX2_CHECKSUM_OFFSET as usize, PCSX2_CHECKSUM_OFFSET as usize + 8);
    a.len() == b.len() && a.len() >= e && a != b && a[..s] == b[..s] && a[e..] == b[e..]
}

/// Converts a raw PS2 image (528-byte pages: 512 data + 16 ECC/spare) into the no-ECC layout
/// (512-byte pages) by dropping the 16 trailing bytes of every page. This is what PCSX2 does when
/// it closes a `.bin`/`.mc2` card (`ConvertRAWtoNoECC`, `MemoryCardFile.cpp:124-152`) [V];
/// independent reimplementation. Returns `None` unless the input has a raw PS2 card size.
pub fn strip_ecc(raw: &[u8]) -> Option<Vec<u8>> {
    if !matches!(layout_from_size(raw.len() as u64), ImageLayout::Ps2Ecc { .. }) {
        return None;
    }
    let mut out = Vec::with_capacity(raw.len() / 528 * 512);
    for page in raw.chunks_exact(528) {
        out.extend_from_slice(&page[..512]);
    }
    Some(out)
}

/// Best-effort serial from a PS2 save directory name such as `BESLES-52831syberia2`:
/// a two-letter prefix (`B` + region letter) followed by `XXXX-NNNNN`.
/// Convention from the PS2 ecosystem [I], confirmed for one title in Phase 0 (T1b) [R].
pub fn serial_from_save_dir(name: &str) -> Option<String> {
    let b = name.as_bytes();
    if b.len() < 12 || b[0] != b'B' || !b[1].is_ascii_uppercase() {
        return None;
    }
    let s = &b[2..12];
    let ok = s[..4].iter().all(|c| c.is_ascii_uppercase())
        && s[4] == b'-'
        && s[5..].iter().all(|c| c.is_ascii_digit());
    ok.then(|| name[2..12].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(layout_from_size(8_650_752), ImageLayout::Ps2Ecc { megabytes: 8 }); // Phase 0: RgsSlot1.ps2
        assert_eq!(layout_from_size(8_388_608), ImageLayout::Ps2NoEcc { megabytes: 8 }); // Phase 0: RgsSlot1.bin
        assert_eq!(layout_from_size(64 * PS2_MB_WITH_ECC), ImageLayout::Ps2Ecc { megabytes: 64 });
        assert_eq!(layout_from_size(131_072), ImageLayout::Ps1);
        assert_eq!(layout_from_size(1024), ImageLayout::Unknown);
    }

    #[test]
    fn formatted_detection() {
        let mut head = PS2_MAGIC.to_vec();
        head.extend_from_slice(b" 1.2.0.0");
        assert!(image_is_formatted(ImageLayout::Ps2Ecc { megabytes: 8 }, &head));
        assert!(!image_is_formatted(ImageLayout::Ps2Ecc { megabytes: 8 }, &[0xFF; 32]));
        assert!(image_is_formatted(ImageLayout::Ps1, b"MC\0\0"));
    }

    #[test]
    fn folder_superblock() {
        let mut sb = vec![0u8; 8192];
        assert!(!folder_superblock_is_formatted(&sb));
        sb[0x16] = 0x6F;
        assert!(folder_superblock_is_formatted(&sb));
        assert!(!folder_superblock_is_formatted(&[])); // PCSX2 creates an empty superblock for new cards
    }

    #[test]
    fn ecc_strip() {
        // Page n: 512 data bytes of value n%200 (never 0xEE), then 16 "ECC" bytes 0xEE.
        let pages = (8 * PS2_MB_WITH_ECC / 528) as usize;
        let mut raw = Vec::with_capacity(pages * 528);
        for n in 0..pages {
            raw.extend(std::iter::repeat((n % 200) as u8).take(512));
            raw.extend(std::iter::repeat(0xEE).take(16));
        }
        let out = strip_ecc(&raw).unwrap();
        assert_eq!(out.len() as u64, 8 * PS2_MB_NO_ECC);
        assert_eq!(layout_from_size(out.len() as u64), ImageLayout::Ps2NoEcc { megabytes: 8 });
        assert!(!out.contains(&0xEE));
        assert_eq!(&out[512 * 7..512 * 8], &[7u8; 512][..]);
        assert!(strip_ecc(&[0u8; 1000]).is_none());
        assert!(strip_ecc(&vec![0u8; 8 * PS2_MB_NO_ECC as usize]).is_none());
    }

    #[test]
    fn checksum_only_diff() {
        let a = vec![0u8; 0x400];
        let mut b = a.clone();
        assert!(!differs_only_in_checksum(&a, &b)); // identical
        b[0x210] = 1;
        b[0x217] = 2;
        assert!(differs_only_in_checksum(&a, &b));
        b[0x218] = 3;
        assert!(!differs_only_in_checksum(&a, &b)); // data outside the checksum changed too
        assert!(!differs_only_in_checksum(&a, &a[..0x300])); // size differs
    }

    #[test]
    fn serial_parsing() {
        assert_eq!(serial_from_save_dir("BESLES-52831syberia2").as_deref(), Some("SLES-52831"));
        assert_eq!(serial_from_save_dir("BASLUS-20946"), Some("SLUS-20946".into()));
        assert_eq!(serial_from_save_dir("BADATA-SYSTEM"), None);
        assert_eq!(serial_from_save_dir("short"), None);
    }
}
