// SPDX-License-Identifier: AGPL-3.0-or-later
//! Local state database (SQLite, WAL, `synchronous=FULL`), plan §4.3.
//!
//! Tables:
//! - `profiles`: one emulator data root on this machine (e.g. a PCSX2 data folder)
//! - `units`: every save unit ever seen, with its current head snapshot
//! - `snapshots`: immutable versions of a unit (manifest JSON; blobs live in the [`Store`](crate::store::Store))
//! - `events`: append-only audit log
//! - `restores`: restore journal (v2)
//! - `game_files`, `settings`: launcher choices made by the user (v3); pointers only
//! - `remote_server`, `remote_units`: optional server sync (v4, ADR-0006)
//!
//! Rows in `snapshots` are never deleted or updated in Phase 1.

use crate::hash::Sha256Hex;
use crate::manifest::{FileEntry, UnitManifest};
use rgs_adapter_api::SaveUnit;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub use rusqlite::Error as DbError;

const SCHEMA_VERSION: i64 = 4;

/// v4: optional sync with a RetroGameSync server (ADR-0006). The device's private key is a file in
/// the state folder, never a database value.
const SCHEMA_V4: &str = "
CREATE TABLE remote_server (
    id           INTEGER PRIMARY KEY CHECK (id = 1),   -- at most one server per state folder
    url          TEXT NOT NULL,
    device_id    TEXT NOT NULL,
    device_name  TEXT NOT NULL,
    paired_at    INTEGER NOT NULL
);
CREATE TABLE remote_units (
    unit_id              INTEGER PRIMARY KEY REFERENCES units(id),
    server_unit_id       INTEGER,
    base_version_id      INTEGER,   -- server version whose content equals units.base_snapshot
    conflict_hash        TEXT,      -- local content already stored on the server as an open conflict
    conflict_version_id  INTEGER,
    updated_at           INTEGER NOT NULL
);
";

/// v3: game image chosen by the user for a serial (launcher; a pointer only, never a copy).
const SCHEMA_V3: &str = "
CREATE TABLE game_files (
    profile_id  INTEGER NOT NULL REFERENCES profiles(id),
    serial      TEXT NOT NULL,   -- upper case, e.g. SLES-52831
    path        TEXT NOT NULL,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (profile_id, serial)
);
CREATE TABLE settings (
    key    TEXT PRIMARY KEY,   -- e.g. pcsx2_exe
    value  TEXT NOT NULL
);
";

/// v2: restore journal (plan §4.4 "atomic file operations", crash recovery).
const SCHEMA_V2: &str = "
CREATE TABLE restores (
    id             INTEGER PRIMARY KEY,
    unit_id        INTEGER NOT NULL REFERENCES units(id),
    snapshot_id    INTEGER NOT NULL REFERENCES snapshots(id),
    pre_snapshot   INTEGER REFERENCES snapshots(id),
    target         TEXT NOT NULL,   -- absolute path of the unit's top-level entry
    staging        TEXT NOT NULL,   -- absolute path of this restore's staging folder
    state          TEXT NOT NULL,   -- staging | swapping | done | aborted | rolled_back | needs_attention
    detail         TEXT NOT NULL DEFAULT '',
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL
);
";

const SCHEMA_V1: &str = "
CREATE TABLE profiles (
    id          INTEGER PRIMARY KEY,
    adapter     TEXT NOT NULL,
    data_root   TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    UNIQUE (adapter, data_root)
);
CREATE TABLE units (
    id            INTEGER PRIMARY KEY,
    profile_id    INTEGER NOT NULL REFERENCES profiles(id),
    card_id       TEXT NOT NULL,
    unit_key      TEXT NOT NULL,
    kind          TEXT NOT NULL,
    root          TEXT NOT NULL,
    game_hint     TEXT,
    head_snapshot INTEGER REFERENCES snapshots(id),
    base_snapshot INTEGER REFERENCES snapshots(id),  -- last synced version (M4)
    first_seen    INTEGER NOT NULL,
    last_seen     INTEGER NOT NULL,
    UNIQUE (profile_id, card_id, unit_key)
);
CREATE TABLE snapshots (
    id          INTEGER PRIMARY KEY,
    unit_id     INTEGER NOT NULL REFERENCES units(id),
    unit_hash   TEXT NOT NULL,
    total_size  INTEGER NOT NULL,
    file_count  INTEGER NOT NULL,
    files_json  TEXT NOT NULL,
    reason      TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX snapshots_by_unit ON snapshots(unit_id, id);
CREATE TABLE events (
    id          INTEGER PRIMARY KEY,
    ts          INTEGER NOT NULL,
    kind        TEXT NOT NULL,
    unit_id     INTEGER REFERENCES units(id),
    detail      TEXT NOT NULL
);
";

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Debug, Clone, Serialize)]
pub struct UnitRow {
    pub id: i64,
    pub card_id: String,
    pub unit_key: String,
    pub kind: String,
    pub game_hint: Option<String>,
    pub head_snapshot: Option<i64>,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotRow {
    pub id: i64,
    pub unit_id: i64,
    pub unit_hash: Sha256Hex,
    pub total_size: u64,
    pub file_count: u64,
    pub reason: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalRow {
    pub id: i64,
    pub unit_id: i64,
    pub snapshot_id: i64,
    pub pre_snapshot: Option<i64>,
    pub target: String,
    pub staging: String,
    pub state: String,
    pub detail: String,
}

/// The server this state folder is paired with (ADR-0006).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoteServer {
    pub url: String,
    pub device_id: String,
    pub device_name: String,
    pub paired_at: i64,
}

/// Sync state of one unit with the paired server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RemoteUnitRow {
    pub server_unit_id: Option<i64>,
    pub base_version_id: Option<i64>,
    pub conflict_hash: Option<String>,
    pub conflict_version_id: Option<i64>,
}

pub struct StateDb {
    conn: Connection,
}

fn kind_str(u: &SaveUnit) -> String {
    serde_json::to_value(u.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

fn bad_data(msg: String) -> DbError {
    DbError::FromSqlConversionFailure(0, rusqlite::types::Type::Text, msg.into())
}

impl StateDb {
    pub fn open(path: &Path) -> Result<Self, DbError> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, DbError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, DbError> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION || version < 0 {
            return Err(bad_data(format!("state database has schema version {version}, this build supports {SCHEMA_VERSION}; refusing to touch it")));
        }
        if version < 1 {
            conn.execute_batch(&format!("BEGIN; {SCHEMA_V1} PRAGMA user_version = 1; COMMIT;"))?;
        }
        if version < 2 {
            conn.execute_batch(&format!("BEGIN; {SCHEMA_V2} PRAGMA user_version = 2; COMMIT;"))?;
        }
        if version < 3 {
            conn.execute_batch(&format!("BEGIN; {SCHEMA_V3} PRAGMA user_version = 3; COMMIT;"))?;
        }
        if version < 4 {
            conn.execute_batch(&format!("BEGIN; {SCHEMA_V4} PRAGMA user_version = 4; COMMIT;"))?;
        }
        Ok(StateDb { conn })
    }

    /// Returns the id of the profile for `(adapter, data_root)`, creating it if needed.
    pub fn profile_id(&self, adapter: &str, data_root: &str) -> Result<i64, DbError> {
        self.conn
            .execute("INSERT INTO profiles (adapter, data_root, created_at) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING", params![adapter, data_root, now()])?;
        self.conn.query_row("SELECT id FROM profiles WHERE adapter = ?1 AND data_root = ?2", params![adapter, data_root], |r| r.get(0))
    }

    /// Remembers the game image the user chose for `serial` in this profile.
    pub fn set_game_file(&self, profile_id: i64, serial: &str, path: &str) -> Result<(), DbError> {
        self.conn.execute(
            "INSERT INTO game_files (profile_id, serial, path, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (profile_id, serial) DO UPDATE SET path = excluded.path, updated_at = excluded.updated_at",
            params![profile_id, serial.to_ascii_uppercase(), path, now()],
        )?;
        Ok(())
    }

    /// User-chosen game images of a profile: `(serial, path)`.
    pub fn game_files(&self, profile_id: i64) -> Result<Vec<(String, String)>, DbError> {
        let mut st = self.conn.prepare("SELECT serial, path FROM game_files WHERE profile_id = ?1 ORDER BY serial")?;
        let rows = st.query_map(params![profile_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, DbError> {
        self.conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0)).optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), DbError> {
        self.conn.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value", params![key, value])?;
        Ok(())
    }

    pub fn clear_game_file(&self, profile_id: i64, serial: &str) -> Result<(), DbError> {
        self.conn.execute("DELETE FROM game_files WHERE profile_id = ?1 AND serial = ?2", params![profile_id, serial.to_ascii_uppercase()])?;
        Ok(())
    }

    /// Records that `unit` was seen now and returns its id.
    pub fn touch_unit(&self, profile_id: i64, unit: &SaveUnit) -> Result<i64, DbError> {
        let t = now();
        self.conn.execute(
            "INSERT INTO units (profile_id, card_id, unit_key, kind, root, game_hint, first_seen, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT (profile_id, card_id, unit_key) DO UPDATE SET
                kind = excluded.kind, root = excluded.root, game_hint = excluded.game_hint, last_seen = excluded.last_seen",
            params![profile_id, unit.card_id, unit.unit_key, kind_str(unit), unit.root.to_string_lossy(), unit.game_hint, t],
        )?;
        self.conn.query_row(
            "SELECT id FROM units WHERE profile_id = ?1 AND card_id = ?2 AND unit_key = ?3",
            params![profile_id, unit.card_id, unit.unit_key],
            |r| r.get(0),
        )
    }

    pub fn find_unit(&self, profile_id: i64, card_id: &str, unit_key: &str) -> Result<Option<i64>, DbError> {
        self.conn
            .query_row("SELECT id FROM units WHERE profile_id = ?1 AND card_id = ?2 AND unit_key = ?3", params![profile_id, card_id, unit_key], |r| r.get(0))
            .optional()
    }

    pub fn units(&self, profile_id: i64) -> Result<Vec<UnitRow>, DbError> {
        let mut st = self
            .conn
            .prepare("SELECT id, card_id, unit_key, kind, game_hint, head_snapshot, last_seen FROM units WHERE profile_id = ?1 ORDER BY card_id, unit_key")?;
        let rows = st.query_map(params![profile_id], |r| {
            Ok(UnitRow {
                id: r.get(0)?,
                card_id: r.get(1)?,
                unit_key: r.get(2)?,
                kind: r.get(3)?,
                game_hint: r.get(4)?,
                head_snapshot: r.get(5)?,
                last_seen: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    fn snapshot_from_row(r: &rusqlite::Row<'_>) -> Result<SnapshotRow, DbError> {
        let h: String = r.get(2)?;
        Ok(SnapshotRow {
            id: r.get(0)?,
            unit_id: r.get(1)?,
            unit_hash: Sha256Hex::parse(&h).ok_or_else(|| bad_data(format!("invalid unit hash '{h}' in database")))?,
            total_size: r.get::<_, i64>(3)? as u64,
            file_count: r.get::<_, i64>(4)? as u64,
            reason: r.get(5)?,
            created_at: r.get(6)?,
        })
    }

    pub fn head(&self, unit_id: i64) -> Result<Option<SnapshotRow>, DbError> {
        self.conn
            .query_row(
                "SELECT s.id, s.unit_id, s.unit_hash, s.total_size, s.file_count, s.reason, s.created_at
                 FROM units u JOIN snapshots s ON s.id = u.head_snapshot WHERE u.id = ?1",
                params![unit_id],
                Self::snapshot_from_row,
            )
            .optional()
    }

    pub fn snapshots(&self, unit_id: i64) -> Result<Vec<SnapshotRow>, DbError> {
        let mut st = self
            .conn
            .prepare("SELECT id, unit_id, unit_hash, total_size, file_count, reason, created_at FROM snapshots WHERE unit_id = ?1 ORDER BY id DESC")?;
        let rows = st.query_map(params![unit_id], Self::snapshot_from_row)?;
        rows.collect()
    }

    /// Manifest of a snapshot, re-validated: the stored unit hash must match the file list.
    pub fn manifest(&self, snapshot_id: i64) -> Result<UnitManifest, DbError> {
        let (json, hash): (String, String) =
            self.conn.query_row("SELECT files_json, unit_hash FROM snapshots WHERE id = ?1", params![snapshot_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let files: Vec<FileEntry> = serde_json::from_str(&json).map_err(|e| bad_data(format!("snapshot {snapshot_id}: {e}")))?;
        let m = UnitManifest::from_entries(files);
        if m.unit_hash.as_str() != hash {
            return Err(bad_data(format!("snapshot {snapshot_id}: manifest does not match its recorded hash")));
        }
        Ok(m)
    }

    /// All snapshot ids, for full-store verification.
    pub fn all_snapshot_ids(&self) -> Result<Vec<i64>, DbError> {
        let mut st = self.conn.prepare("SELECT id FROM snapshots ORDER BY id")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect()
    }

    /// Records a new snapshot and makes it the unit's head, atomically. All blobs must already be
    /// in the store (the caller guarantees ordering: blobs first, then this row).
    pub fn insert_snapshot(&mut self, unit_id: i64, m: &UnitManifest, reason: &str) -> Result<i64, DbError> {
        let json = serde_json::to_string(&m.files).map_err(|e| bad_data(e.to_string()))?;
        let total: u64 = m.files.iter().map(|f| f.size).sum();
        let t = now();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO snapshots (unit_id, unit_hash, total_size, file_count, files_json, reason, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![unit_id, m.unit_hash.as_str(), total as i64, m.files.len() as i64, json, reason, t],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute("UPDATE units SET head_snapshot = ?1 WHERE id = ?2", params![id, unit_id])?;
        tx.execute(
            "INSERT INTO events (ts, kind, unit_id, detail) VALUES (?1, 'snapshot', ?2, ?3)",
            params![t, unit_id, format!("snapshot {id} {} ({reason})", m.unit_hash)],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Records a version that came from elsewhere (e.g. downloaded from the server) **without**
    /// making it the head: the head always describes what is on disk. A restore makes it the head
    /// once it is verified in place. All blobs must already be in the store.
    pub fn insert_snapshot_detached(&mut self, unit_id: i64, m: &UnitManifest, reason: &str) -> Result<i64, DbError> {
        let json = serde_json::to_string(&m.files).map_err(|e| bad_data(e.to_string()))?;
        let total: u64 = m.files.iter().map(|f| f.size).sum();
        let t = now();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO snapshots (unit_id, unit_hash, total_size, file_count, files_json, reason, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![unit_id, m.unit_hash.as_str(), total as i64, m.files.len() as i64, json, reason, t],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO events (ts, kind, unit_id, detail) VALUES (?1, 'snapshot_received', ?2, ?3)",
            params![t, unit_id, format!("snapshot {id} {} ({reason})", m.unit_hash)],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Latest snapshot of a unit with exactly this content, if any (to avoid duplicate rows).
    pub fn snapshot_with_hash(&self, unit_id: i64, unit_hash: &Sha256Hex) -> Result<Option<i64>, DbError> {
        self.conn
            .query_row("SELECT id FROM snapshots WHERE unit_id = ?1 AND unit_hash = ?2 ORDER BY id DESC LIMIT 1", params![unit_id, unit_hash.as_str()], |r| {
                r.get(0)
            })
            .optional()
    }

    /// Returns the id of a unit known only from elsewhere (not yet on disk here), creating its row.
    /// Discovery updates `root` and `last_seen` once the unit exists on disk.
    pub fn ensure_unit(&self, profile_id: i64, card_id: &str, unit_key: &str, kind: &str, root: &str, game_hint: Option<&str>) -> Result<i64, DbError> {
        let t = now();
        self.conn.execute(
            "INSERT INTO units (profile_id, card_id, unit_key, kind, root, game_hint, first_seen, last_seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT (profile_id, card_id, unit_key) DO NOTHING",
            params![profile_id, card_id, unit_key, kind, root, game_hint, t],
        )?;
        self.conn
            .query_row("SELECT id FROM units WHERE profile_id = ?1 AND card_id = ?2 AND unit_key = ?3", params![profile_id, card_id, unit_key], |r| r.get(0))
    }

    /// Unit id and identity of a snapshot.
    pub fn snapshot_unit_info(&self, snapshot_id: i64) -> Result<Option<(i64, String, String)>, DbError> {
        self.conn
            .query_row("SELECT u.id, u.card_id, u.unit_key FROM snapshots s JOIN units u ON u.id = s.unit_id WHERE s.id = ?1", params![snapshot_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()
    }

    /// Sets the unit's head to an existing snapshot of the same unit (after a verified restore).
    pub fn set_head(&self, unit_id: i64, snapshot_id: i64) -> Result<(), DbError> {
        let n = self.conn.execute(
            "UPDATE units SET head_snapshot = ?1 WHERE id = ?2 AND EXISTS (SELECT 1 FROM snapshots WHERE id = ?1 AND unit_id = ?2)",
            params![snapshot_id, unit_id],
        )?;
        if n != 1 {
            return Err(bad_data(format!("snapshot {snapshot_id} does not belong to unit {unit_id}")));
        }
        Ok(())
    }

    pub fn set_base(&self, unit_id: i64, snapshot_id: Option<i64>) -> Result<(), DbError> {
        self.conn.execute("UPDATE units SET base_snapshot = ?1 WHERE id = ?2", params![snapshot_id, unit_id])?;
        Ok(())
    }

    pub fn base(&self, unit_id: i64) -> Result<Option<SnapshotRow>, DbError> {
        self.conn
            .query_row(
                "SELECT s.id, s.unit_id, s.unit_hash, s.total_size, s.file_count, s.reason, s.created_at
                 FROM units u JOIN snapshots s ON s.id = u.base_snapshot WHERE u.id = ?1",
                params![unit_id],
                Self::snapshot_from_row,
            )
            .optional()
    }

    pub fn snapshot(&self, snapshot_id: i64) -> Result<Option<SnapshotRow>, DbError> {
        self.conn
            .query_row(
                "SELECT id, unit_id, unit_hash, total_size, file_count, reason, created_at FROM snapshots WHERE id = ?1",
                params![snapshot_id],
                Self::snapshot_from_row,
            )
            .optional()
    }

    // ------------------------------------------------------------ server sync (v4)

    pub fn remote_server(&self) -> Result<Option<RemoteServer>, DbError> {
        self.conn
            .query_row("SELECT url, device_id, device_name, paired_at FROM remote_server WHERE id = 1", [], |r| {
                Ok(RemoteServer { url: r.get(0)?, device_id: r.get(1)?, device_name: r.get(2)?, paired_at: r.get(3)? })
            })
            .optional()
    }

    /// Records a completed pairing. Refuses to replace an existing pairing (unpair first), so sync
    /// state of one server can never be applied to another.
    pub fn set_remote_server(&self, s: &RemoteServer) -> Result<(), DbError> {
        if self.remote_server()?.is_some() {
            return Err(bad_data("this state folder is already paired with a server; unpair first".into()));
        }
        self.conn.execute(
            "INSERT INTO remote_server (id, url, device_id, device_name, paired_at) VALUES (1, ?1, ?2, ?3, ?4)",
            params![s.url, s.device_id, s.device_name, s.paired_at],
        )?;
        self.log_event("server_paired", None, &format!("paired with {} as device {}", s.url, s.device_id))
    }

    /// Forgets the server and every unit's sync state, in one transaction. Local snapshots are kept.
    pub fn clear_remote(&mut self) -> Result<(), DbError> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM remote_units", [])?;
        tx.execute("UPDATE units SET base_snapshot = NULL", [])?;
        tx.execute("DELETE FROM remote_server", [])?;
        tx.execute("INSERT INTO events (ts, kind, unit_id, detail) VALUES (?1, 'server_unpaired', NULL, 'server sync state cleared')", params![now()])?;
        tx.commit()
    }

    pub fn remote_unit(&self, unit_id: i64) -> Result<RemoteUnitRow, DbError> {
        Ok(self
            .conn
            .query_row(
                "SELECT server_unit_id, base_version_id, conflict_hash, conflict_version_id FROM remote_units WHERE unit_id = ?1",
                params![unit_id],
                |r| Ok(RemoteUnitRow { server_unit_id: r.get(0)?, base_version_id: r.get(1)?, conflict_hash: r.get(2)?, conflict_version_id: r.get(3)? }),
            )
            .optional()?
            .unwrap_or_default())
    }

    /// Both sides agree on `snapshot_id` (= server version `version_id`): it becomes the unit's base
    /// and any recorded conflict is cleared. One transaction.
    pub fn mark_synced(&mut self, unit_id: i64, snapshot_id: i64, server_unit_id: i64, version_id: i64) -> Result<(), DbError> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "UPDATE units SET base_snapshot = ?1 WHERE id = ?2 AND EXISTS (SELECT 1 FROM snapshots WHERE id = ?1 AND unit_id = ?2)",
            params![snapshot_id, unit_id],
        )?;
        if n != 1 {
            return Err(bad_data(format!("snapshot {snapshot_id} does not belong to unit {unit_id}")));
        }
        tx.execute(
            "INSERT INTO remote_units (unit_id, server_unit_id, base_version_id, conflict_hash, conflict_version_id, updated_at)
             VALUES (?1, ?2, ?3, NULL, NULL, ?4)
             ON CONFLICT (unit_id) DO UPDATE SET server_unit_id = excluded.server_unit_id, base_version_id = excluded.base_version_id,
                conflict_hash = NULL, conflict_version_id = NULL, updated_at = excluded.updated_at",
            params![unit_id, server_unit_id, version_id, now()],
        )?;
        tx.execute(
            "INSERT INTO events (ts, kind, unit_id, detail) VALUES (?1, 'synced', ?2, ?3)",
            params![now(), unit_id, format!("snapshot {snapshot_id} = server version {version_id}")],
        )?;
        tx.commit()
    }

    /// The local content `unit_hash` was stored on the server next to its head as an open conflict.
    /// The base stays unchanged until the user decides.
    pub fn mark_conflict_stored(&self, unit_id: i64, server_unit_id: i64, unit_hash: &Sha256Hex, version_id: i64) -> Result<(), DbError> {
        self.conn.execute(
            "INSERT INTO remote_units (unit_id, server_unit_id, base_version_id, conflict_hash, conflict_version_id, updated_at)
             VALUES (?1, ?2, NULL, ?3, ?4, ?5)
             ON CONFLICT (unit_id) DO UPDATE SET server_unit_id = excluded.server_unit_id, conflict_hash = excluded.conflict_hash,
                conflict_version_id = excluded.conflict_version_id, updated_at = excluded.updated_at",
            params![unit_id, server_unit_id, unit_hash.as_str(), version_id, now()],
        )?;
        self.log_event("conflict_stored", Some(unit_id), &format!("local {unit_hash} kept on the server as conflict version {version_id}"))
    }

    // ------------------------------------------------------------ restore journal

    pub fn journal_begin(&self, unit_id: i64, snapshot_id: i64, target: &str, staging: &str) -> Result<i64, DbError> {
        let t = now();
        self.conn.execute(
            "INSERT INTO restores (unit_id, snapshot_id, target, staging, state, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, 'staging', ?5, ?5)",
            params![unit_id, snapshot_id, target, staging, t],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn journal_set_staging(&self, id: i64, staging: &str) -> Result<(), DbError> {
        self.conn.execute("UPDATE restores SET staging = ?2, updated_at = ?3 WHERE id = ?1", params![id, staging, now()])?;
        Ok(())
    }

    pub fn journal_set(&self, id: i64, state: &str, pre_snapshot: Option<i64>, detail: &str) -> Result<(), DbError> {
        self.conn.execute(
            "UPDATE restores SET state = ?2, pre_snapshot = COALESCE(?3, pre_snapshot), detail = ?4, updated_at = ?5 WHERE id = ?1",
            params![id, state, pre_snapshot, detail, now()],
        )?;
        let unit: Option<i64> = self.conn.query_row("SELECT unit_id FROM restores WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
        self.log_event(&format!("restore_{state}"), unit, &format!("restore {id}: {detail}"))
    }

    /// Restores that did not reach a final state (crash or power loss in between).
    pub fn journal_open(&self) -> Result<Vec<JournalRow>, DbError> {
        let mut st = self.conn.prepare(
            "SELECT id, unit_id, snapshot_id, pre_snapshot, target, staging, state, detail FROM restores
             WHERE state IN ('staging', 'swapping', 'needs_attention') ORDER BY id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(JournalRow {
                id: r.get(0)?,
                unit_id: r.get(1)?,
                snapshot_id: r.get(2)?,
                pre_snapshot: r.get(3)?,
                target: r.get(4)?,
                staging: r.get(5)?,
                state: r.get(6)?,
                detail: r.get(7)?,
            })
        })?;
        rows.collect()
    }

    pub fn log_event(&self, kind: &str, unit_id: Option<i64>, detail: &str) -> Result<(), DbError> {
        self.conn.execute("INSERT INTO events (ts, kind, unit_id, detail) VALUES (?1, ?2, ?3, ?4)", params![now(), kind, unit_id, detail])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_files_upsert_and_clear() {
        let db = StateDb::open_in_memory().unwrap();
        let p = db.profile_id("pcsx2", "C:/x").unwrap();
        let q = db.profile_id("pcsx2", "C:/y").unwrap();
        db.set_game_file(p, "sles-52831", "D:/a.chd").unwrap();
        db.set_game_file(p, "SLES-52831", "D:/b.chd").unwrap();
        db.set_game_file(q, "SLES-52831", "D:/other.chd").unwrap();
        assert_eq!(db.game_files(p).unwrap(), vec![("SLES-52831".to_string(), "D:/b.chd".to_string())]);
        db.clear_game_file(p, "sles-52831").unwrap();
        assert!(db.game_files(p).unwrap().is_empty());
        assert_eq!(db.game_files(q).unwrap().len(), 1);
        assert_eq!(db.setting("pcsx2_exe").unwrap(), None);
        db.set_setting("pcsx2_exe", "C:/a.exe").unwrap();
        db.set_setting("pcsx2_exe", "C:/b.exe").unwrap();
        assert_eq!(db.setting("pcsx2_exe").unwrap().as_deref(), Some("C:/b.exe"));
    }

    #[test]
    fn remote_sync_state() {
        let mut db = StateDb::open_in_memory().unwrap();
        let s = RemoteServer { url: "https://x".into(), device_id: "d1".into(), device_name: "PC".into(), paired_at: 5 };
        db.set_remote_server(&s).unwrap();
        assert_eq!(db.remote_server().unwrap(), Some(s.clone()));
        assert!(db.set_remote_server(&s).is_err(), "a second pairing must not replace the first");

        let p = db.profile_id("pcsx2", "C:/x").unwrap();
        let unit = SaveUnit {
            adapter: "pcsx2".into(),
            card_id: "Mcd001.ps2".into(),
            unit_key: "Mcd001.ps2".into(),
            kind: rgs_adapter_api::UnitKind::RawImage,
            root: "C:/x".into(),
            files: vec![],
            game_hint: None,
        };
        let u = db.touch_unit(p, &unit).unwrap();
        let m = UnitManifest::from_entries(vec![FileEntry { rel_path: "Mcd001.ps2".into(), size: 1, sha256: Sha256Hex::of_bytes(b"x") }]);
        let snap = db.insert_snapshot(u, &m, "test").unwrap();
        assert_eq!(db.remote_unit(u).unwrap(), RemoteUnitRow::default());
        assert!(db.mark_synced(u, 999, 7, 70).is_err());

        db.mark_conflict_stored(u, 7, &m.unit_hash, 71).unwrap();
        let r = db.remote_unit(u).unwrap();
        assert_eq!((r.conflict_hash.as_deref(), r.conflict_version_id, r.base_version_id), (Some(m.unit_hash.as_str()), Some(71), None));
        assert!(db.base(u).unwrap().is_none());

        db.mark_synced(u, snap, 7, 72).unwrap();
        let r = db.remote_unit(u).unwrap();
        assert_eq!((r.server_unit_id, r.base_version_id, r.conflict_hash), (Some(7), Some(72), None));
        assert_eq!(db.base(u).unwrap().unwrap().id, snap);

        // A received version is recorded without moving the head.
        let m2 = UnitManifest::from_entries(vec![FileEntry { rel_path: "Mcd001.ps2".into(), size: 1, sha256: Sha256Hex::of_bytes(b"y") }]);
        let got = db.insert_snapshot_detached(u, &m2, "pulled").unwrap();
        assert_eq!(db.head(u).unwrap().unwrap().id, snap);
        assert_eq!(db.snapshot_with_hash(u, &m2.unit_hash).unwrap(), Some(got));
        let other = db.ensure_unit(p, "Mcd002.ps2", "Mcd002.ps2", "raw_image", "C:/x/memcards", None).unwrap();
        assert_eq!(db.ensure_unit(p, "Mcd002.ps2", "Mcd002.ps2", "raw_image", "elsewhere", None).unwrap(), other);
        assert!(db.head(other).unwrap().is_none());

        db.clear_remote().unwrap();
        assert!(db.remote_server().unwrap().is_none());
        assert_eq!(db.remote_unit(u).unwrap(), RemoteUnitRow::default());
        assert!(db.base(u).unwrap().is_none());
        assert_eq!(db.head(u).unwrap().unwrap().id, snap, "local versions survive unpairing");
    }

    #[test]
    fn v2_database_upgrades_in_place() {
        let dir = std::env::temp_dir().join(format!("rgs-db-v2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!("BEGIN; {SCHEMA_V1} PRAGMA user_version = 1; COMMIT; BEGIN; {SCHEMA_V2} PRAGMA user_version = 2; COMMIT;")).unwrap();
            c.execute("INSERT INTO profiles (adapter, data_root, created_at) VALUES ('pcsx2', 'C:/x', 1)", []).unwrap();
        }
        let db = StateDb::open(&path).unwrap();
        let v: i64 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        assert_eq!(db.profile_id("pcsx2", "C:/x").unwrap(), 1);
        assert!(db.remote_server().unwrap().is_none());
        db.set_game_file(1, "SLES-1", "D:/g.iso").unwrap();
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
