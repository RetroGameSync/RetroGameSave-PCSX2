// SPDX-License-Identifier: AGPL-3.0-or-later
//! Content-addressed blob store (plan §4.3, ADR-0003 proposal).
//!
//! Layout below the store root:
//! - `objects/sha256/<aa>/<full-hash>` — immutable blobs, marked read-only
//! - `tmp/` — staging for writes in progress (same volume as `objects/`, so rename is atomic)
//!
//! Write protocol for every blob: copy into `tmp/` while hashing → `fsync` → rename to its final
//! name → `fsync` of the directory (Unix; on Windows NTFS journals the rename itself).
//! A crash at any point leaves either no object or a complete one; leftovers in `tmp/` are
//! harmless and are never read.
//!
//! The store has **no delete operation** in Phase 1: no code path can remove a backup.

use crate::hash::{sha256_file, Sha256Hex};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

/// Result of checking one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectState {
    Ok,
    Missing,
    Corrupt { actual: Sha256Hex },
}

impl Store {
    /// Opens (and creates if needed) a store at `root`.
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(root.join("objects").join("sha256"))?;
        fs::create_dir_all(root.join("tmp"))?;
        Ok(Store { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn object_path(&self, hash: &Sha256Hex) -> PathBuf {
        let h = hash.as_str();
        self.root.join("objects").join("sha256").join(&h[..2]).join(h)
    }

    fn tmp_path(&self) -> PathBuf {
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        self.root.join("tmp").join(format!("{}-{n}.part", std::process::id()))
    }

    /// Copies `src` into the store. Returns the hash and size of the bytes actually copied,
    /// which is what the caller must record (not a hash taken at another time).
    pub fn put_file(&self, src: &Path) -> io::Result<(Sha256Hex, u64)> {
        let tmp = self.tmp_path();
        let result = (|| {
            let mut input = File::open(src)?;
            let mut out = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            let mut hasher = Sha256::new();
            let mut buf = vec![0u8; 64 * 1024];
            let mut total = 0u64;
            loop {
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                out.write_all(&buf[..n])?;
                total += n as u64;
            }
            out.sync_all()?;
            drop(out);
            let hash = Sha256Hex::from_digest(&hasher.finalize());
            self.commit_tmp(&tmp, &hash)?;
            Ok((hash, total))
        })();
        if tmp.exists() {
            let _ = fs::remove_file(&tmp); // only our own staging file
        }
        result
    }

    /// Stores bytes received from elsewhere (e.g. a server) under `expected`. The bytes are hashed
    /// while written; if they do not hash to `expected` nothing is stored and an error returned.
    pub fn put_bytes(&self, data: &[u8], expected: &Sha256Hex) -> io::Result<()> {
        let actual = Sha256Hex::of_bytes(data);
        if &actual != expected {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("received data hashes to {actual}, expected {expected}")));
        }
        let tmp = self.tmp_path();
        let result = (|| {
            let mut out = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            out.write_all(data)?;
            out.sync_all()?;
            drop(out);
            // Re-hash what is on disk before it gets its content address.
            let (on_disk, _) = sha256_file(&tmp)?;
            if &on_disk != expected {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "temporary copy does not match its hash"));
            }
            self.commit_tmp(&tmp, expected)
        })();
        if tmp.exists() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    /// Moves a fully written, synced temp file to its content address.
    fn commit_tmp(&self, tmp: &Path, hash: &Sha256Hex) -> io::Result<()> {
        let dest = self.object_path(hash);
        let dir = dest.parent().expect("object path has a parent");
        fs::create_dir_all(dir)?;
        match self.check(hash)? {
            ObjectState::Ok => return Ok(()), // deduplicated; the temp copy is discarded
            ObjectState::Corrupt { .. } => {
                // Self-heal: replace a damaged object with verified bytes of the same content.
                set_readonly(&dest, false)?;
            }
            ObjectState::Missing => {}
        }
        fs::rename(tmp, &dest)?;
        set_readonly(&dest, true)?;
        sync_dir(dir)?;
        Ok(())
    }

    /// Re-hashes an object and compares it to its name.
    pub fn check(&self, hash: &Sha256Hex) -> io::Result<ObjectState> {
        match sha256_file(&self.object_path(hash)) {
            Ok((actual, _)) if &actual == hash => Ok(ObjectState::Ok),
            Ok((actual, _)) => Ok(ObjectState::Corrupt { actual }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(ObjectState::Missing),
            Err(e) => Err(e),
        }
    }

    /// Reads an object and verifies its hash before returning it ("verify before use").
    pub fn read_verified(&self, hash: &Sha256Hex) -> io::Result<Vec<u8>> {
        let data = fs::read(self.object_path(hash))?;
        let actual = Sha256Hex::of_bytes(&data);
        if &actual != hash {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("object {hash} is corrupt (content hashes to {actual})")));
        }
        Ok(data)
    }
}

fn set_readonly(p: &Path, ro: bool) -> io::Result<()> {
    let mut perm = fs::metadata(p)?.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(ro);
    fs::set_permissions(p, perm)
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    // Windows: directories cannot be opened for FlushFileBuffers with std; NTFS journals the
    // rename metadata. [I] Revisit with FILE_FLAG_BACKUP_SEMANTICS if power-loss tests demand it.
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) struct TempDir(pub PathBuf);
    impl TempDir {
        pub(crate) fn new(tag: &str) -> Self {
            let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("rgs-core-{tag}-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            // Objects are read-only; clear the flag so the test directory can be removed.
            fn walk(p: &Path) {
                if let Ok(rd) = fs::read_dir(p) {
                    for e in rd.flatten() {
                        let q = e.path();
                        if q.is_dir() {
                            walk(&q);
                        } else {
                            let _ = set_readonly(&q, false);
                        }
                    }
                }
            }
            walk(&self.0);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn put_dedup_and_verify() {
        let t = TempDir::new("store");
        let store = Store::open(t.0.join("store")).unwrap();
        let src = t.0.join("a.bin");
        fs::write(&src, b"save data").unwrap();
        let (h1, n) = store.put_file(&src).unwrap();
        assert_eq!(n, 9);
        assert_eq!(h1, Sha256Hex::of_bytes(b"save data"));
        let (h2, _) = store.put_file(&src).unwrap();
        assert_eq!(h1, h2);
        assert_eq!(store.read_verified(&h1).unwrap(), b"save data");
        assert!(fs::metadata(store.object_path(&h1)).unwrap().permissions().readonly());
        assert_eq!(fs::read_dir(t.0.join("store").join("tmp")).unwrap().count(), 0, "no staging leftovers");
    }

    #[test]
    fn put_bytes_accepts_only_matching_content() {
        let t = TempDir::new("putbytes");
        let store = Store::open(t.0.join("store")).unwrap();
        let h = Sha256Hex::of_bytes(b"from server");
        assert_eq!(store.put_bytes(b"from servex", &h).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(store.check(&h).unwrap(), ObjectState::Missing, "wrong bytes are never stored");
        store.put_bytes(b"from server", &h).unwrap();
        store.put_bytes(b"from server", &h).unwrap();
        assert_eq!(store.read_verified(&h).unwrap(), b"from server");
        assert_eq!(fs::read_dir(t.0.join("store").join("tmp")).unwrap().count(), 0);
    }

    #[test]
    fn corrupt_object_is_detected_and_refused() {
        let t = TempDir::new("corrupt");
        let store = Store::open(t.0.join("store")).unwrap();
        let src = t.0.join("a.bin");
        fs::write(&src, b"original").unwrap();
        let (h, _) = store.put_file(&src).unwrap();
        let obj = store.object_path(&h);
        set_readonly(&obj, false).unwrap();
        fs::write(&obj, b"originaX").unwrap();
        assert!(matches!(store.check(&h).unwrap(), ObjectState::Corrupt { .. }));
        assert_eq!(store.read_verified(&h).unwrap_err().kind(), io::ErrorKind::InvalidData);
        // Storing the same content again repairs the object.
        store.put_file(&src).unwrap();
        assert_eq!(store.check(&h).unwrap(), ObjectState::Ok);
    }

    #[test]
    fn missing_object() {
        let t = TempDir::new("missing");
        let store = Store::open(&t.0).unwrap();
        assert_eq!(store.check(&Sha256Hex::of_bytes(b"nope")).unwrap(), ObjectState::Missing);
    }

    #[test]
    fn unreadable_source_leaves_no_object() {
        let t = TempDir::new("nosrc");
        let store = Store::open(&t.0).unwrap();
        assert!(store.put_file(&t.0.join("does-not-exist")).is_err());
        assert_eq!(fs::read_dir(t.0.join("tmp")).unwrap().count(), 0);
    }
}
