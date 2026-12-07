// SPDX-License-Identifier: AGPL-3.0-or-later
//! End-to-end tests against the real RetroGameSync server, started in this process on 127.0.0.1
//! with a temporary data folder. Only generated save data; no emulator involved.

use rgs_adapter_api::{SaveUnit, UnitFile, UnitKind};
use rgs_core::db::StateDb;
use rgs_core::snapshot::snapshot_unit;
use rgs_core::store::Store;
use rgs_remote::{push_all, start_pairing, unpair, PairingPoll, PushOutcome, RemoteError, Session};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PASSWORD: &str = "test-password-123";

struct Server {
    url: String,
    rt: tokio::runtime::Runtime,
    state: rgs_server::state::AppState,
    dir: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rgs-remote-{tag}-{}-{}", std::process::id(), rgs_server::util::random_id().unwrap()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

impl Server {
    fn start() -> Self {
        let dir = temp("server");
        let cfg = rgs_server::config::Config { data_dir: dir.clone(), ..Default::default() };
        let state = rgs_server::build_state(cfg, Arc::new(rgs_server::util::SystemClock)).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let router = rgs_server::api::router(state.clone());
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        rt.spawn(async move { axum::serve(listener, router).await.unwrap() });
        let s = Server { url, rt, state, dir };
        s.add_user("alice");
        s
    }

    fn add_user(&self, name: &str) {
        let hash = rgs_server::auth::hash_password(PASSWORD).unwrap();
        let (name, now, db) = (name.to_string(), self.state.now(), self.state.db.clone());
        self.rt.block_on(db.call(move |c| rgs_server::api::accounts::create_user(c, now, &name, &hash, rgs_protocol::api::Role::Member))).unwrap();
    }
}

/// The browser side: a logged-in dashboard session.
struct Browser {
    url: String,
    cookie: String,
    csrf: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

impl Browser {
    fn login(s: &Server, user: &str) -> Self {
        let mut r = agent()
            .post(format!("{}/api/v1/auth/login", s.url))
            .header("content-type", "application/json")
            .send(json!({"username": user, "password": PASSWORD}).to_string())
            .unwrap();
        assert_eq!(r.status(), 200);
        let cookie = r.headers().get("set-cookie").unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let v: Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
        Browser { url: s.url.clone(), cookie, csrf: v["csrf_token"].as_str().unwrap().to_string() }
    }

    fn send(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let req = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}/api/v1{path}", self.url))
            .header("cookie", &self.cookie)
            .header("x-csrf-token", &self.csrf)
            .header("content-type", "application/json")
            .body(body.map(|b| b.to_string()).unwrap_or_default())
            .unwrap();
        let mut r = agent().run(req).unwrap();
        let st = r.status().as_u16();
        let text = r.body_mut().read_to_string().unwrap_or_default();
        (st, serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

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

    /// Pairs through the real flow: code shown here, entered in the browser.
    fn pair(&self, s: &Server, b: &Browser, name: &str) -> String {
        let p = start_pairing(&self.db, &s.url, name).unwrap();
        assert_eq!(p.poll(&self.db, &self.dir).unwrap(), PairingPoll::Waiting);
        let (st, v) = b.send("POST", "/devices/pair", Some(json!({"code": p.code})));
        assert_eq!(st, 201, "{v}");
        match p.poll(&self.db, &self.dir).unwrap() {
            PairingPoll::Completed(server) => server.device_id,
            other => panic!("{other:?}"),
        }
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

fn units(b: &Browser) -> Vec<Value> {
    let (st, v) = b.send("GET", "/units", None);
    assert_eq!(st, 200);
    v.as_array().unwrap().clone()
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
