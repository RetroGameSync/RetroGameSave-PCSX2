// SPDX-License-Identifier: AGPL-3.0-or-later
//! Session lock, quiescence gate and the passive-mode watcher state machine (plan M5, §4.3).
//!
//! - **Session lock:** an OS file lock on `<state>/locks/<profile>.lock`. Only one RetroGameSync
//!   process may change state or emulator data for a profile at a time. The OS releases the lock
//!   if the process dies, so a crash never leaves a stale lock behind.
//! - **Quiescence gate:** data may be touched only while the lock is held **and** no emulator
//!   process is running. Callers re-check right before every rename (see `restore`).
//! - **Watcher:** a pure state machine fed with "is the emulator running?" observations, so the
//!   decisions are testable without real processes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Something that can tell whether the emulator is running. Implemented with real process
/// listings by adapters and with fakes in tests.
pub trait ProcessProbe {
    /// Names of matching running processes; an error must be treated as "running".
    fn running(&self) -> io::Result<Vec<String>>;
}

/// Exclusive lock for one profile, held until dropped.
#[derive(Debug)]
pub struct SessionLock {
    _file: File,
    path: PathBuf,
}

impl SessionLock {
    /// Tries to take the lock without waiting.
    pub fn try_acquire(state_dir: &Path, profile_id: i64, purpose: &str) -> io::Result<Self> {
        let dir = state_dir.join("locks");
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("profile-{profile_id}.lock"));
        // Holder description lives in a separate file: on Windows a locked file cannot be read.
        let info = dir.join(format!("profile-{profile_id}.holder"));
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                let holder = fs::read_to_string(&info).unwrap_or_else(|_| "unknown".into());
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    format!("another RetroGameSync process is working on this profile ({})", holder.trim()),
                ));
            }
            Err(fs::TryLockError::Error(e)) => return Err(e),
        }
        // Informational only; the OS lock is what counts.
        if let Ok(mut f) = File::create(&info) {
            let _ = write!(f, "pid {}: {purpose}", std::process::id());
        }
        Ok(SessionLock { _file: file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// `Ok` if the emulator is not running. Errors from the probe count as "running".
pub fn check_quiescent(probe: &dyn ProcessProbe) -> Result<(), String> {
    match probe.running() {
        Ok(p) if p.is_empty() => Ok(()),
        Ok(p) => Err(format!("emulator is running ({})", p.join(", "))),
        Err(e) => Err(format!("cannot determine whether the emulator is running ({e})")),
    }
}

/// What the watcher wants the caller to do after an observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchAction {
    /// Nothing to do.
    Idle,
    /// The emulator just started: data is in use from now on; do not touch it.
    SessionStarted,
    /// The emulator has been gone for long enough: snapshot everything now.
    SnapshotNow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchState {
    /// First observation not yet made.
    Unknown,
    Running,
    /// Emulator gone; counting quiet observations before acting.
    Settling(u32),
    Idle,
}

/// Mode B (passive) watcher. Snapshots once at startup if the emulator is not running, then after
/// every session, once the emulator has been absent for `settle` consecutive observations.
/// (Phase 0: cards are complete on disk when the process has exited [R]; settling guards against
/// quick restarts and probe glitches.)
#[derive(Debug)]
pub struct Watcher {
    state: WatchState,
    settle: u32,
}

impl Watcher {
    pub fn new(settle: u32) -> Self {
        Watcher { state: WatchState::Unknown, settle: settle.max(1) }
    }

    /// Feeds one observation. `running` = emulator process present (probe errors must be passed as `true`).
    pub fn observe(&mut self, running: bool) -> WatchAction {
        use WatchState::*;
        let (next, action) = match (self.state, running) {
            (Running, true) => (Running, WatchAction::Idle),
            (_, true) => (Running, WatchAction::SessionStarted),
            (Unknown, false) | (Running, false) => {
                if self.settle <= 1 {
                    (Idle, WatchAction::SnapshotNow)
                } else {
                    (Settling(1), WatchAction::Idle)
                }
            }
            (Settling(n), false) if n + 1 >= self.settle => (Idle, WatchAction::SnapshotNow),
            (Settling(n), false) => (Settling(n + 1), WatchAction::Idle),
            (Idle, false) => (Idle, WatchAction::Idle),
        };
        self.state = next;
        action
    }

    /// Call when a snapshot attempt failed (e.g. lock busy) so it is retried on the next quiet tick.
    pub fn retry_later(&mut self) {
        if self.state == WatchState::Idle {
            self.state = WatchState::Settling(self.settle.saturating_sub(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::TempDir;
    use std::cell::RefCell;

    struct FakeProbe(RefCell<Vec<io::Result<Vec<String>>>>);
    impl ProcessProbe for FakeProbe {
        fn running(&self) -> io::Result<Vec<String>> {
            self.0.borrow_mut().remove(0)
        }
    }

    #[test]
    fn gate_treats_errors_as_running() {
        let p = FakeProbe(RefCell::new(vec![Ok(vec![]), Ok(vec!["pcsx2-qt.exe".into()]), Err(io::Error::new(io::ErrorKind::Other, "x"))]));
        assert!(check_quiescent(&p).is_ok());
        assert!(check_quiescent(&p).is_err());
        assert!(check_quiescent(&p).is_err());
    }

    #[test]
    fn lock_is_exclusive_and_released_on_drop() {
        let t = TempDir::new("lock");
        let a = SessionLock::try_acquire(&t.0, 1, "test a").unwrap();
        let e = SessionLock::try_acquire(&t.0, 1, "test b").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        assert!(e.to_string().contains("test a"), "{e}");
        // Other profiles are independent.
        let _c = SessionLock::try_acquire(&t.0, 2, "test c").unwrap();
        drop(a);
        SessionLock::try_acquire(&t.0, 1, "test d").unwrap();
    }

    #[test]
    fn watcher_snapshots_at_start_and_after_each_session() {
        use WatchAction::*;
        let mut w = Watcher::new(2);
        let seq = [false, false, false, true, true, false, false, false, true, false, false];
        let got: Vec<WatchAction> = seq.iter().map(|&r| w.observe(r)).collect();
        assert_eq!(got, vec![Idle, SnapshotNow, Idle, SessionStarted, Idle, Idle, SnapshotNow, Idle, SessionStarted, Idle, SnapshotNow]);
    }

    #[test]
    fn watcher_quick_restart_does_not_snapshot_mid_session() {
        use WatchAction::*;
        let mut w = Watcher::new(3);
        assert_eq!(w.observe(true), SessionStarted);
        assert_eq!(w.observe(false), Idle); // gone for one tick
        assert_eq!(w.observe(true), SessionStarted); // restarted: no snapshot happened
        assert_eq!(w.observe(false), Idle);
        assert_eq!(w.observe(false), Idle);
        assert_eq!(w.observe(false), SnapshotNow);
    }

    #[test]
    fn watcher_retries_after_failed_snapshot() {
        use WatchAction::*;
        let mut w = Watcher::new(1);
        assert_eq!(w.observe(false), SnapshotNow);
        w.retry_later();
        assert_eq!(w.observe(false), SnapshotNow);
        assert_eq!(w.observe(false), Idle);
    }
}
