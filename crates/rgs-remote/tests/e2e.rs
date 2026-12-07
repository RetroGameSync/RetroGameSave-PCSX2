// SPDX-License-Identifier: AGPL-3.0-or-later
//! End-to-end tests against the real RetroGameSync server, started in this process on 127.0.0.1
//! with a temporary data folder. Only generated save data; no emulator involved.

use common::{pair, temp, units, Browser, Server};
use rgs_adapter_api::{SaveUnit, UnitFile, UnitKind};
use rgs_core::db::StateDb;
use rgs_core::snapshot::snapshot_unit;
use rgs_core::store::Store;
use rgs_remote::{push_all, start_pairing, unpair, PushOutcome, RemoteError, Session};
use std::path::{Path, PathBuf};

mod common;

struct Device {
    dir: PathBuf,
    db: StateDb,
    store: Store,
    pid: i64,
    cards: PathBuf,
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Device {
    fn new(tag: &str) -> Self {
        let dir = temp(tag);
        let db = StateDb::open(&dir.join("state.db")).unwrap();
        let store = Store::open(dir.join("store")).unwrap();
        let pid = db.profile_id("pcsx2", "testroot").unwrap();
        let cards = dir.join("memcards");
        std::fs::create_dir_all(&cards).unwrap();
        Device { dir, db, store, pid, cards }
    }

    fn pair(&self, s: &Server, b: &Browser, name: &str) -> String {
        pair(&self.db, &self.dir, s, b, name)
    }

    /// Writes a synthetic folder save and snapshots it locally.
    fn save(&mut self, card: &str, key: &str, data: &[u8]) {
        let root = self.cards.join(card);
        let rel = format!("{key}/data.bin");
        let full = root.join(&rel);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(&full, data).unwrap();
        let unit = SaveUnit {
            adapter: "pcsx2".into(),
            card_id: card.into(),
            unit_key: key.into(),
            kind: UnitKind::FolderSaveDir,
            root,
            files: vec![UnitFile { rel_path: rel, size: data.len() as u64 }],
            game_hint: Some("SLES-00000".into()),
        };
        snapshot_unit(&mut self.db, &self.store, self.pid, &unit, "test").unwrap();
    }

    fn push(&mut self) -> Result<Vec<PushOutcome>, RemoteError> {
        let mut session = Session::open(&self.db, &self.dir)?;
        let r = push_all(&mut self.db, &self.store, &mut session, self.pid, "pcsx2", "test")?;
        Ok(r.lines.into_iter().map(|l| l.outcome).collect())
    }
}

#[test]
fn pair_push_conflict_and_revoke() {
    let s = Server::start();
    let b = Browser::login(&s, "alice");

    // Device A pairs and uploads its save.
    let mut a = Device::new("a");
    let a_id = a.pair(&s, &b, "PC A");
    assert!(start_pairing(&a.db, &s.url, "again").is_err(), "a paired state folder refuses a second pairing");
    a.save("Folder.ps2", "BESLES-00000", b"version 1");
    let out = a.push().unwrap();
    let v1 = match out.as_slice() {
        [PushOutcome::Uploaded { version_id, blobs_uploaded: 1 }] => *version_id,
        other => panic!("{other:?}"),
    };
    // Nothing changed: no upload.
    assert_eq!(a.push().unwrap(), vec![PushOutcome::InSync { version_id: v1 }]);

    // A changes the save: new head on the server.
    a.save("Folder.ps2", "BESLES-00000", b"version 2");
    let v2 = match a.push().unwrap().as_slice() {
        [PushOutcome::Uploaded { version_id, .. }] => *version_id,
        other => panic!("{other:?}"),
    };
    assert_ne!(v1, v2);
    let u = &units(&b)[0];
    assert_eq!(u["head"]["id"], v2);
    assert_eq!(u["version_count"], 2);

    // Device B has an independently created save of the same unit: kept next to the head.
    let mut d = Device::new("b");
    d.pair(&s, &b, "PC B");
    d.save("Folder.ps2", "BESLES-00000", b"other device");
    let conflict = match d.push().unwrap().as_slice() {
        [PushOutcome::ConflictStored { version_id, .. }] => *version_id,
        other => panic!("{other:?}"),
    };
    assert_eq!(d.push().unwrap(), vec![PushOutcome::ConflictPending { version_id: conflict }]);
    let u = &units(&b)[0];
    assert_eq!(u["head"]["id"], v2, "a conflict never moves the head");
    assert_eq!(u["open_conflicts"], 1);

    // Device C has exactly the server's content: in sync; then A pushes again → C sees "remote newer".
    let mut c = Device::new("c");
    c.pair(&s, &b, "PC C");
    c.save("Folder.ps2", "BESLES-00000", b"version 2");
    assert_eq!(c.push().unwrap(), vec![PushOutcome::InSync { version_id: v2 }]);
    a.save("Folder.ps2", "BESLES-00000", b"version 3");
    let v3 = match a.push().unwrap().as_slice() {
        [PushOutcome::Uploaded { version_id, .. }] => *version_id,
        other => panic!("{other:?}"),
    };
    assert_eq!(c.push().unwrap(), vec![PushOutcome::RemoteNewer { version_id: v3 }]);

    // C changes its (old) save too: both changed → conflict, never overwriting v3.
    c.save("Folder.ps2", "BESLES-00000", b"version 2 changed on C");
    assert!(matches!(c.push().unwrap().as_slice(), [PushOutcome::ConflictStored { .. }]));
    assert_eq!(units(&b)[0]["head"]["id"], v3);

    // Revoking A in the dashboard locks it out immediately.
    let (st, _) = b.send("DELETE", &format!("/devices/{a_id}"), None);
    assert!(st == 200 || st == 204, "{st}");
    assert!(matches!(a.push(), Err(RemoteError::DeviceRevoked)), "revoked device must not sync");

    // Unpairing forgets the server but keeps every local version.
    unpair(&mut a.db, &a.dir).unwrap();
    assert!(matches!(a.push(), Err(RemoteError::NotPaired)));
    let uid = a.db.find_unit(a.pid, "Folder.ps2", "BESLES-00000").unwrap().unwrap();
    assert_eq!(a.db.snapshots(uid).unwrap().len(), 3);
    assert!(a.db.base(uid).unwrap().is_none());
}

#[test]
fn identical_content_is_uploaded_once() {
    let s = Server::start();
    let b = Browser::login(&s, "alice");
    let mut a = Device::new("blobs");
    a.pair(&s, &b, "PC");
    a.save("Folder.ps2", "A", b"same bytes");
    a.save("Folder.ps2", "B", b"same bytes");
    let out = a.push().unwrap();
    let uploaded: usize = out
        .iter()
        .map(|o| match o {
            PushOutcome::Uploaded { blobs_uploaded, .. } => *blobs_uploaded,
            other => panic!("{other:?}"),
        })
        .sum();
    assert_eq!(uploaded, 1, "identical content is uploaded once");
    assert_eq!(units(&b).len(), 2);
}

#[test]
fn plain_http_to_other_hosts_is_refused() {
    let d = Device::new("url");
    for url in ["http://192.168.1.10:8080", "http://saves.example.org"] {
        assert!(matches!(start_pairing(&d.db, url, "PC"), Err(RemoteError::BadUrl(_))), "{url}");
    }
    assert!(d.db.remote_server().unwrap().is_none());
    let _ = Path::new(&d.dir);
}
