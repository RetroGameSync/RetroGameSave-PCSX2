// SPDX-License-Identifier: AGPL-3.0-or-later
//! Download tests: two simulated computers with their own (generated) PCSX2 data folders and the
//! real server. Versions are applied through `rgs_app::execute_restore_if_unchanged`, the same
//! guarded restore path the CLI uses. No emulator, no real saves.

use common::{pair, temp, units, Browser, Server};
use rgs_app::{GuardedRestore, State};
use rgs_core::restore::RestoreOutcome;
use rgs_pcsx2::config::LocateOptions;
use rgs_pcsx2::Pcsx2Adapter;
use rgs_remote::{fetch, plan_pull, push_all, record_applied, PushOutcome, RemoteError, Session};
use std::path::PathBuf;

mod common;

const CARD: &str = "Mcd001.ps2";
/// An 8 MB PS2 card image with ECC (size PCSX2 uses for `.ps2` files).
const CARD_SIZE: usize = 8 * 1024 * 1056;

struct Pc {
    dir: PathBuf,
    st: State,
    adapter: Pcsx2Adapter,
    root: PathBuf,
}

impl Drop for Pc {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, PartialEq)]
enum Applied {
    Restored,
    AlreadyCurrent,
    LocalChanged,
}

impl Pc {
    fn new(tag: &str) -> Self {
        let dir = temp(tag);
        let root = dir.join("PCSX2");
        std::fs::create_dir_all(root.join("inis")).unwrap();
        std::fs::create_dir_all(root.join("memcards")).unwrap();
        let st = rgs_app::open_state(Some(dir.join("state"))).unwrap();
        let adapter = rgs_app::locate(&LocateOptions { data_root: Some(root.clone()), ..Default::default() }).unwrap();
        Pc { dir, st, adapter, root }
    }

    fn card_path(&self) -> PathBuf {
        self.root.join("memcards").join(CARD)
    }

    /// Writes a card image whose content is identified by `tag`.
    fn write_card(&self, tag: &[u8]) {
        let mut data = vec![0u8; CARD_SIZE];
        data[..tag.len()].copy_from_slice(tag);
        std::fs::write(self.card_path(), data).unwrap();
    }

    fn card_tag(&self, len: usize) -> Option<Vec<u8>> {
        std::fs::read(self.card_path()).ok().map(|d| d[..len].to_vec())
    }

    fn backup(&mut self) {
        let (lines, _) = rgs_app::backup_now(&mut self.st, &self.adapter, "test").unwrap();
        assert!(lines.iter().all(|l| l.error.is_none()), "{lines:?}");
    }

    fn pid(&self) -> i64 {
        rgs_app::profile_id(&self.st, &self.adapter).unwrap()
    }

    fn push(&mut self) -> Vec<PushOutcome> {
        let pid = self.pid();
        let mut s = Session::open(&self.st.db, &self.st.dir).unwrap();
        push_all(&mut self.st.db, &self.st.store, &mut s, pid, "pcsx2", "test").unwrap().lines.into_iter().map(|l| l.outcome).collect()
    }

    /// The CLI's pull flow: plan, fetch + verify, guarded restore, record.
    fn pull_with(&mut self, before_apply: impl Fn(&Pc)) -> Result<Vec<Applied>, RemoteError> {
        let pid = self.pid();
        let mut s = Session::open(&self.st.db, &self.st.dir)?;
        let plan = plan_pull(&self.st.db, &mut s, pid, "pcsx2")?;
        let root = self.root.join("memcards").to_string_lossy().into_owned();
        let mut out = Vec::new();
        for item in &plan.items {
            let f = fetch(&mut self.st.db, &self.st.store, &mut s, pid, item, &root)?;
            before_apply(self);
            match rgs_app::execute_restore_if_unchanged(&mut self.st, &self.adapter, f.snapshot_id, item.expected_local.as_ref()).unwrap() {
                GuardedRestore::Done { outcome, .. } => {
                    record_applied(&mut self.st.db, &f)?;
                    out.push(match outcome {
                        RestoreOutcome::Restored { .. } => Applied::Restored,
                        RestoreOutcome::AlreadyCurrent { .. } => Applied::AlreadyCurrent,
                    });
                }
                GuardedRestore::LocalChanged { .. } => out.push(Applied::LocalChanged),
            }
        }
        Ok(out)
    }

    fn pull(&mut self) -> Vec<Applied> {
        self.pull_with(|_| {}).unwrap()
    }

    fn versions(&self) -> usize {
        let uid = self.st.db.find_unit(self.pid(), CARD, CARD).unwrap().unwrap();
        self.st.db.snapshots(uid).unwrap().len()
    }
}

#[test]
fn pull_new_and_changed_cards_through_guarded_restore() {
    let s = Server::start();
    let b = Browser::login(&s, "alice");
    let mut a = Pc::new("pull-a");
    let mut c = Pc::new("pull-b");
    pair(&a.st.db, &a.st.dir, &s, &b, "A");
    pair(&c.st.db, &c.st.dir, &s, &b, "B");

    a.write_card(b"A1");
    a.backup();
    assert!(matches!(a.push().as_slice(), [PushOutcome::Uploaded { .. }]));

    // B has no card yet: it is created from the server version.
    assert_eq!(c.pull(), vec![Applied::Restored]);
    assert_eq!(c.card_tag(2).as_deref(), Some(&b"A1"[..]));
    assert!(matches!(c.push().as_slice(), [PushOutcome::InSync { .. }]));
    assert!(c.pull().is_empty(), "nothing left to pull");

    // A plays again; B takes over the new version, its own old content stays as a version.
    a.write_card(b"A2");
    a.backup();
    a.push();
    c.backup();
    assert_eq!(c.pull(), vec![Applied::Restored]);
    assert_eq!(c.card_tag(2).as_deref(), Some(&b"A2"[..]));
    assert_eq!(c.versions(), 2, "the replaced content (A1) is kept locally");
    assert!(matches!(c.push().as_slice(), [PushOutcome::InSync { .. }]));
}

#[test]
fn local_change_after_planning_is_never_overwritten() {
    let s = Server::start();
    let b = Browser::login(&s, "alice");
    let mut a = Pc::new("guard-a");
    let mut c = Pc::new("guard-b");
    pair(&a.st.db, &a.st.dir, &s, &b, "A");
    pair(&c.st.db, &c.st.dir, &s, &b, "B");
    a.write_card(b"A1");
    a.backup();
    a.push();
    c.pull();
    a.write_card(b"A2");
    a.backup();
    a.push();

    // B saves in the game between the decision and the restore (simulated).
    let r = c.pull_with(|pc| pc.write_card(b"B-local")).unwrap();
    assert_eq!(r, vec![Applied::LocalChanged]);
    assert_eq!(c.card_tag(7).as_deref(), Some(&b"B-local"[..]), "the newer local save stays");

    // Next backup + push: both changed → kept next to the server head, never over it.
    c.backup();
    assert!(matches!(c.push().as_slice(), [PushOutcome::ConflictStored { .. }]));
    assert!(c.pull().is_empty(), "a conflict is never pulled");
    assert_eq!(units(&b)[0]["open_conflicts"], 1);
}

#[test]
fn corrupt_server_data_is_rejected_before_anything_changes() {
    let s = Server::start();
    let b = Browser::login(&s, "alice");
    let mut a = Pc::new("bad-a");
    let mut c = Pc::new("bad-b");
    pair(&a.st.db, &a.st.dir, &s, &b, "A");
    pair(&c.st.db, &c.st.dir, &s, &b, "B");
    c.write_card(b"B-old");
    c.backup();
    c.push();
    a.pull();
    a.write_card(b"A-new");
    a.backup();
    a.push();

    // Damage the blob on the server's disk.
    let h = rgs_core::Sha256Hex::of_bytes(&std::fs::read(a.card_path()).unwrap());
    let blob = s.dir.join("blobs").join("objects").join("sha256").join(&h.as_str()[..2]).join(h.as_str());
    let mut perm = std::fs::metadata(&blob).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    std::fs::set_permissions(&blob, perm).unwrap();
    let mut data = std::fs::read(&blob).unwrap();
    data[100] ^= 0xff;
    std::fs::write(&blob, data).unwrap();

    c.backup();
    assert!(c.pull_with(|_| {}).is_err(), "damaged data must be refused");
    assert_eq!(c.card_tag(5).as_deref(), Some(&b"B-old"[..]), "the card on disk is untouched");
    assert_eq!(c.st.store.check(&h).unwrap(), rgs_core::store::ObjectState::Missing, "nothing damaged was stored");
    assert_eq!(c.versions(), 1, "no version recorded for the failed download");
}
