// SPDX-License-Identifier: AGPL-3.0-or-later
//! Shared harness: the real RetroGameSync server in-process on 127.0.0.1 with a temporary data
//! folder, and a logged-in "browser". Generated data only.
#![allow(dead_code)]

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

pub const PASSWORD: &str = "test-password-123";

pub struct Server {
    pub url: String,
    pub rt: tokio::runtime::Runtime,
    pub state: rgs_server::state::AppState,
    pub dir: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rgs-remote-{tag}-{}-{}", std::process::id(), rgs_server::util::random_id().unwrap()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

impl Server {
    pub fn start() -> Self {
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

    pub fn add_user(&self, name: &str) {
        let hash = rgs_server::auth::hash_password(PASSWORD).unwrap();
        let (name, now, db) = (name.to_string(), self.state.now(), self.state.db.clone());
        self.rt.block_on(db.call(move |c| rgs_server::api::accounts::create_user(c, now, &name, &hash, rgs_protocol::api::Role::Member))).unwrap();
    }
}

/// The browser side: a logged-in dashboard session.
pub struct Browser {
    url: String,
    cookie: String,
    csrf: String,
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

impl Browser {
    pub fn login(s: &Server, user: &str) -> Self {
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

    pub fn send(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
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

pub fn units(b: &Browser) -> Vec<Value> {
    let (st, v) = b.send("GET", "/units", None);
    assert_eq!(st, 200);
    v.as_array().cloned().unwrap_or_default()
}

/// Pairs a state folder through the real flow: code shown on the device, entered in the browser.
pub fn pair(db: &rgs_core::db::StateDb, dir: &std::path::Path, s: &Server, b: &Browser, name: &str) -> String {
    let p = rgs_remote::start_pairing(db, &s.url, name).unwrap();
    assert_eq!(p.poll(db, dir).unwrap(), rgs_remote::PairingPoll::Waiting);
    let (st, v) = b.send("POST", "/devices/pair", Some(json!({"code": p.code})));
    assert_eq!(st, 201, "{v}");
    match p.poll(db, dir).unwrap() {
        rgs_remote::PairingPoll::Completed(server) => server.device_id,
        other => panic!("{other:?}"),
    }
}
