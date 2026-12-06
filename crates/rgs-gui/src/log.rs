// SPDX-License-Identifier: AGPL-3.0-or-later
//! Plain-text log file for testers (ADR-0005): `<state>/logs/retrogamesync.log`, rotated at 1 MiB
//! (one old file, `retrogamesync.log.1`, is kept). Records actions and errors with paths, never
//! save contents. Logging never fails a command: write errors are ignored.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_BYTES: u64 = 1024 * 1024;

pub struct Log {
    path: Option<PathBuf>,
    lock: Mutex<()>,
}

impl Log {
    pub fn new(state_dir: Option<PathBuf>) -> Self {
        Self { path: state_dir.map(|d| d.join("logs").join("retrogamesync.log")), lock: Mutex::new(()) }
    }

    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    pub fn info(&self, msg: impl AsRef<str>) {
        self.write("INFO ", msg.as_ref());
    }

    pub fn error(&self, msg: impl AsRef<str>) {
        self.write("ERROR", msg.as_ref());
    }

    fn write(&self, level: &str, msg: &str) {
        let Some(path) = &self.path else { return };
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
            let _ = std::fs::rename(path, path.with_extension("log.1"));
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{} {level} {}", rgs_core::time::format_utc(now), msg.replace('\n', " | "));
        }
    }
}
