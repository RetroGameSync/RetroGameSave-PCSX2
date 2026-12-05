// SPDX-License-Identifier: AGPL-3.0-or-later
//! Unit manifests: the content identity of a [`SaveUnit`].
//!
//! The unit hash is SHA-256 over a canonical text listing of `path \0 size \0 sha256 \n`
//! lines in byte-wise sorted path order. Two units with identical file sets and contents
//! have the same hash on every OS; timestamps are deliberately excluded.

use crate::hash::{sha256_file, Sha256Hex};
use rgs_adapter_api::SaveUnit;
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub rel_path: String,
    pub size: u64,
    pub sha256: Sha256Hex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitManifest {
    pub files: Vec<FileEntry>,
    pub unit_hash: Sha256Hex,
}

impl UnitManifest {
    /// Builds a manifest from already hashed entries (sorted internally).
    pub fn from_entries(mut files: Vec<FileEntry>) -> Self {
        files.sort_by(|a, b| a.rel_path.as_bytes().cmp(b.rel_path.as_bytes()));
        let mut canon = Vec::new();
        for f in &files {
            canon.extend_from_slice(f.rel_path.as_bytes());
            canon.push(0);
            canon.extend_from_slice(f.size.to_string().as_bytes());
            canon.push(0);
            canon.extend_from_slice(f.sha256.as_str().as_bytes());
            canon.push(b'\n');
        }
        let unit_hash = Sha256Hex::of_bytes(&canon);
        UnitManifest { files, unit_hash }
    }

    /// Hashes every file of `unit` from disk. Fails if a file changed size since discovery,
    /// which indicates concurrent modification (the caller must treat the unit as unstable).
    pub fn compute(unit: &SaveUnit) -> io::Result<Self> {
        let mut entries = Vec::with_capacity(unit.files.len());
        for f in &unit.files {
            let path = unit.root.join(f.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
            let (sha256, size) = sha256_file(&path)?;
            if size != f.size {
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    format!(
                        "{} changed size during hashing ({} -> {} bytes); unit is not stable",
                        path.display(),
                        f.size,
                        size
                    ),
                ));
            }
            entries.push(FileEntry { rel_path: f.rel_path.clone(), size, sha256 });
        }
        Ok(Self::from_entries(entries))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(p: &str, data: &[u8]) -> FileEntry {
        FileEntry { rel_path: p.into(), size: data.len() as u64, sha256: Sha256Hex::of_bytes(data) }
    }

    #[test]
    fn order_independent() {
        let a = UnitManifest::from_entries(vec![e("b", b"2"), e("a", b"1")]);
        let b = UnitManifest::from_entries(vec![e("a", b"1"), e("b", b"2")]);
        assert_eq!(a.unit_hash, b.unit_hash);
    }

    #[test]
    fn content_change_changes_hash() {
        let a = UnitManifest::from_entries(vec![e("a", b"1")]);
        let b = UnitManifest::from_entries(vec![e("a", b"2")]);
        assert_ne!(a.unit_hash, b.unit_hash);
    }

    #[test]
    fn rename_changes_hash() {
        let a = UnitManifest::from_entries(vec![e("a", b"1")]);
        let b = UnitManifest::from_entries(vec![e("A", b"1")]);
        assert_ne!(a.unit_hash, b.unit_hash);
    }

    #[test]
    fn added_empty_file_changes_hash() {
        let a = UnitManifest::from_entries(vec![e("a", b"1")]);
        let b = UnitManifest::from_entries(vec![e("a", b"1"), e("z", b"")]);
        assert_ne!(a.unit_hash, b.unit_hash);
    }
}
