use super::Database;
use crate::error::StorageError;
use rusqlite::params;

// G1/US-010: serialized directly by the CLI `sessions export --format json`.
#[derive(Debug, Clone, serde::Serialize)]
pub struct MirrorSession {
    pub id: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub device_id: String,
    pub transport: String,
    pub control_mode: String,
    pub platform: String,
    pub session_key_fp: String,
    pub encryption_algo: String,
    pub kex_algo: String,
    pub codec: Option<String>,
    pub avg_latency_ms: Option<f64>,
    pub p95_latency_ms: Option<f64>,
    pub peak_bitrate_kbps: Option<i64>,
    pub avg_bitrate_kbps: Option<f64>,
    pub bytes_received: i64,
    pub bytes_sent: i64,
    pub frames_received: i64,
    pub frames_dropped: i64,
    pub disconnect_reason: Option<String>,
    pub error_message: Option<String>,
    // NOTE: `recording_path` (DB column, TEXT) is LEGACY — kept for schema
    // stability, never written since the recording feature was removed
    // (Track C). No migration; the column stays always-NULL.
}

impl MirrorSession {
    /// A session about to begin: both transports (USB `session.rs`, WiFi
    /// `wifi.rs`) wrote this identical ~40-line literal (G1⑤) — fixed columns
    /// (platform/encryption/kex/codec + zeroed stats) live here; only id,
    /// start time, device, transport, control mode, and SAS differ per call.
    pub fn starting(
        id: impl Into<String>,
        started_at: i64,
        device_id: impl Into<String>,
        transport: &str,
        control_mode: &str,
        session_key_fp: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            started_at,
            ended_at: None,
            device_id: device_id.into(),
            transport: transport.to_string(),
            control_mode: control_mode.to_string(),
            platform: "android".to_string(),
            session_key_fp: session_key_fp.into(),
            encryption_algo: "chacha20-poly1305".to_string(),
            kex_algo: "x25519".to_string(),
            codec: Some("h264".to_string()),
            avg_latency_ms: None,
            p95_latency_ms: None,
            peak_bitrate_kbps: None,
            avg_bitrate_kbps: None,
            bytes_received: 0,
            bytes_sent: 0,
            frames_received: 0,
            frames_dropped: 0,
            disconnect_reason: None,
            error_message: None,
        }
    }
}

impl Database {
    pub fn insert_session(&self, session: &MirrorSession) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        // `mirror_sessions.device_id` is a FK to `devices.id`, but mirroring
        // itself never registers devices (bundled SQLite compiles with
        // SQLITE_DEFAULT_FOREIGN_KEYS=1). Without this stub every audit row
        // violated the FK and session history silently stayed empty — G1
        // requires the rows to actually land. Existing device rows win.
        conn.execute(
            "INSERT OR IGNORE INTO devices (id, created_at, updated_at, serial, platform)
             VALUES (?1, ?2, ?2, ?1, ?3)",
            params![session.device_id, session.started_at, session.platform],
        )?;
        conn.execute(
            "INSERT INTO mirror_sessions (
                id, started_at, ended_at, device_id, transport, control_mode, platform, 
                session_key_fp, encryption_algo, kex_algo, codec, avg_latency_ms, 
                p95_latency_ms, peak_bitrate_kbps, avg_bitrate_kbps, bytes_received, 
                bytes_sent, frames_received, frames_dropped, disconnect_reason, 
                error_message
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 
                ?16, ?17, ?18, ?19, ?20, ?21
            )",
            params![
                session.id,
                session.started_at,
                session.ended_at,
                session.device_id,
                session.transport,
                session.control_mode,
                session.platform,
                session.session_key_fp,
                session.encryption_algo,
                session.kex_algo,
                session.codec,
                session.avg_latency_ms,
                session.p95_latency_ms,
                session.peak_bitrate_kbps,
                session.avg_bitrate_kbps,
                session.bytes_received,
                session.bytes_sent,
                session.frames_received,
                session.frames_dropped,
                session.disconnect_reason,
                session.error_message
            ],
        )?;
        Ok(())
    }

    pub fn update_session(&self, session: &MirrorSession) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE mirror_sessions SET
                ended_at = ?2, codec = ?3, avg_latency_ms = ?4, p95_latency_ms = ?5,
                peak_bitrate_kbps = ?6, avg_bitrate_kbps = ?7, bytes_received = ?8,
                bytes_sent = ?9, frames_received = ?10, frames_dropped = ?11,
                disconnect_reason = ?12, error_message = ?13
            WHERE id = ?1",
            params![
                session.id,
                session.ended_at,
                session.codec,
                session.avg_latency_ms,
                session.p95_latency_ms,
                session.peak_bitrate_kbps,
                session.avg_bitrate_kbps,
                session.bytes_received,
                session.bytes_sent,
                session.frames_received,
                session.frames_dropped,
                session.disconnect_reason,
                session.error_message
            ],
        )?;
        Ok(())
    }

    /// Close a session row with final stats + `disconnect_reason`. Guarded by
    /// `ended_at IS NULL`: the reader task and `stop_session`'s fallback race
    /// to close the same row, and a second close would overwrite the real end
    /// time (inflating exported durations).
    ///
    /// G4-a: both closers now write stats and a reason — the reader path
    /// passes its live counters and `"connection_lost"`; the `stop_session`
    /// fallback (user stop / auto-pause; the abort kills the reader task
    /// before it can close) passes the shared session counters and the
    /// caller's reason. The old `update_session_end_fallback` wrote neither
    /// and had identical SQL — folded in here.
    pub fn update_session_end(
        &self,
        id: &str,
        ended_at: i64,
        bytes_received: i64,
        frames_received: i64,
        disconnect_reason: Option<&str>,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE mirror_sessions SET ended_at = ?1, bytes_received = ?2,
                frames_received = ?3, disconnect_reason = ?4
             WHERE id = ?5 AND ended_at IS NULL",
            params![
                ended_at,
                bytes_received,
                frames_received,
                disconnect_reason,
                id
            ],
        )?;
        Ok(())
    }

    /// Opt-in control-event audit row (scorecard: `control_events` with
    /// default-off opt-in — callers gate on
    /// [`Self::is_control_events_enabled`] before writing). Timestamp comes
    /// from the same local clock every audit column uses. An insert failure
    /// (session already pruned) must not break input — callers log and
    /// continue.
    pub fn record_control_event(
        &self,
        session_id: &str,
        event_type: &str,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        conn.execute(
            "INSERT INTO control_events (session_id, event_timestamp, event_type)
             VALUES (?1, ?2, ?3)",
            params![session_id, now, event_type],
        )?;
        Ok(())
    }

    /// Audit query for `openmirror sessions export` (G1 / US-010): sessions
    /// started at or after `since` (unix seconds), newest first.
    pub fn list_sessions(&self, since: Option<i64>) -> Result<Vec<MirrorSession>, StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT id, started_at, ended_at, device_id, transport, control_mode, platform,
                session_key_fp, encryption_algo, kex_algo, codec, avg_latency_ms,
                p95_latency_ms, peak_bitrate_kbps, avg_bitrate_kbps, bytes_received,
                bytes_sent, frames_received, frames_dropped, disconnect_reason,
                error_message
             FROM mirror_sessions
             WHERE started_at >= ?1
             ORDER BY started_at DESC",
        )?;
        let rows = stmt.query_map(params![since.unwrap_or(0)], |row| {
            Ok(MirrorSession {
                id: row.get(0)?,
                started_at: row.get(1)?,
                ended_at: row.get(2)?,
                device_id: row.get(3)?,
                transport: row.get(4)?,
                control_mode: row.get(5)?,
                platform: row.get(6)?,
                session_key_fp: row.get(7)?,
                encryption_algo: row.get(8)?,
                kex_algo: row.get(9)?,
                codec: row.get(10)?,
                avg_latency_ms: row.get(11)?,
                p95_latency_ms: row.get(12)?,
                peak_bitrate_kbps: row.get(13)?,
                avg_bitrate_kbps: row.get(14)?,
                bytes_received: row.get(15)?,
                bytes_sent: row.get(16)?,
                frames_received: row.get(17)?,
                frames_dropped: row.get(18)?,
                disconnect_reason: row.get(19)?,
                error_message: row.get(20)?,
            })
        })?;
        let mut sessions = Vec::new();
        for row in rows {
            sessions.push(row?);
        }
        Ok(sessions)
    }

    /// G3 retention clock: delete audit rows started strictly before `cutoff`
    /// (unix seconds), together with their `control_events`/`notifications`
    /// children (FKs are on in bundled SQLite — children-first in one
    /// transaction, or pruning fails / orphans the moment those tables have
    /// rows). Returns parent rows removed.
    pub fn prune_sessions(&self, cutoff: i64) -> Result<usize, StorageError> {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM control_events WHERE session_id IN
             (SELECT id FROM mirror_sessions WHERE started_at < ?1)",
            params![cutoff],
        )?;
        tx.execute(
            "DELETE FROM notifications WHERE session_id IN
             (SELECT id FROM mirror_sessions WHERE started_at < ?1)",
            params![cutoff],
        )?;
        let removed = tx.execute(
            "DELETE FROM mirror_sessions WHERE started_at < ?1",
            params![cutoff],
        )?;
        tx.commit()?;
        Ok(removed)
    }

    /// G3 manual deletion (Privacy settings): remove ALL session history —
    /// rows and their control-event children — returning rows removed.
    /// `devices` (paired-device registry) and session-less `notifications`
    /// are not session history and are kept; recordings are untouched here.
    pub fn clear_all_sessions(&self) -> Result<usize, StorageError> {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM control_events", [])?;
        tx.execute("DELETE FROM notifications WHERE session_id IS NOT NULL", [])?;
        let removed = tx.execute("DELETE FROM mirror_sessions", [])?;
        tx.commit()?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, started_at: i64) -> MirrorSession {
        MirrorSession {
            id: id.to_string(),
            started_at,
            ended_at: Some(started_at + 60),
            device_id: "emulator-5554".to_string(),
            transport: "wifi".to_string(),
            control_mode: "quic".to_string(),
            platform: "android".to_string(),
            session_key_fp: "sas-fp".to_string(),
            encryption_algo: "chacha20-poly1305".to_string(),
            kex_algo: "x25519".to_string(),
            codec: Some("h264".to_string()),
            avg_latency_ms: None,
            p95_latency_ms: None,
            peak_bitrate_kbps: None,
            avg_bitrate_kbps: None,
            bytes_received: 1234,
            bytes_sent: 0,
            frames_received: 60,
            frames_dropped: 0,
            disconnect_reason: None,
            error_message: None,
        }
    }

    #[test]
    fn list_sessions_filters_since_and_orders_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("test.db")).unwrap();
        db.insert_session(&sample("a", 100)).unwrap();
        db.insert_session(&sample("b", 200)).unwrap();
        db.insert_session(&sample("c", 300)).unwrap();

        // Regression guard: without a devices row the FK rejected every audit
        // insert (bundled SQLite has foreign keys ON by default).
        assert!(
            db.get_device_by_serial("emulator-5554").unwrap().is_some(),
            "insert_session must auto-create the devices stub row"
        );

        let all = db.list_sessions(None).unwrap();
        assert_eq!(
            all.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["c", "b", "a"],
            "no filter must return newest first"
        );

        let filtered = db.list_sessions(Some(200)).unwrap();
        assert_eq!(
            filtered.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["c", "b"],
            "--since must filter by started_at"
        );

        // US-010: rows must serialize for `sessions export --format json`.
        let json = serde_json::to_string(&filtered[0]).unwrap();
        assert!(json.contains("\"device_id\""), "missing device_id: {json}");
        assert!(json.contains("\"transport\""), "missing transport: {json}");
        assert!(
            json.contains("\"started_at\""),
            "missing started_at: {json}"
        );
    }

    #[test]
    fn prune_and_clear_session_history() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("test.db")).unwrap();
        db.insert_session(&sample("old", 100)).unwrap();
        db.insert_session(&sample("mid", 200)).unwrap();
        db.insert_session(&sample("new", 300)).unwrap();

        // Child rows ride the same clock (FKs are on in bundled SQLite):
        // control events for two sessions, one session-bound notification,
        // one session-less device notification that is NOT history.
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO control_events (session_id, event_timestamp, event_type)
                 VALUES ('old', 100, 'key')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO control_events (session_id, event_timestamp, event_type)
                 VALUES ('new', 300, 'key')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO notifications (id, created_at, type, title, session_id)
                 VALUES ('n-old', 100, 'info', 't', 'old')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO notifications (id, created_at, type, title, session_id)
                 VALUES ('n-device', 100, 'info', 't', NULL)",
                [],
            )
            .unwrap();
        }

        // G3 retention clock: strictly-before cutoff; the boundary row stays.
        let removed = db.prune_sessions(200).unwrap();
        assert_eq!(removed, 1, "rows started before the cutoff are deleted");
        let ids: Vec<_> = db
            .list_sessions(None)
            .unwrap()
            .iter()
            .map(|s| s.id.clone())
            .collect();
        assert_eq!(ids, ["new", "mid"], "boundary + newer rows survive");
        {
            let conn = db.conn.lock().unwrap();
            let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
            assert_eq!(
                count("SELECT COUNT(*) FROM control_events WHERE session_id = 'old'"),
                0,
                "children of pruned rows are pruned with them"
            );
            assert_eq!(
                count("SELECT COUNT(*) FROM control_events WHERE session_id = 'new'"),
                1,
                "children of surviving rows stay"
            );
            assert_eq!(
                count("SELECT COUNT(*) FROM notifications WHERE id = 'n-old'"),
                0,
                "session-bound notification pruned with its session"
            );
            assert_eq!(
                count("SELECT COUNT(*) FROM notifications WHERE id = 'n-device'"),
                1,
                "session-less device notification is not history — survives prune"
            );
        }

        // G3 manual deletion (Privacy settings): honest count, history gone.
        let cleared = db.clear_all_sessions().unwrap();
        assert_eq!(cleared, 2);
        assert!(db.list_sessions(None).unwrap().is_empty());
        {
            let conn = db.conn.lock().unwrap();
            let ce: i64 = conn
                .query_row("SELECT COUNT(*) FROM control_events", [], |r| r.get(0))
                .unwrap();
            assert_eq!(ce, 0, "clear removes every control event");
            let nd: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM notifications WHERE id = 'n-device'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(nd, 1, "device notification survives a history clear");
        }
    }

    #[test]
    fn update_session_end_writes_stats_and_reason_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("test.db")).unwrap();
        // `sample()` closes the row (ended_at = started+60); the closer is
        // guarded by `ended_at IS NULL`, so start from an open row.
        let mut open = sample("s", 100);
        open.ended_at = None;
        db.insert_session(&open).unwrap();

        // G4-a: both closers carry stats + reason now (pause/user stops used
        // to leave NULL stats and no reason via the old fallback).
        db.update_session_end("s", 160, 4096, 60, Some("auto_pause"))
            .unwrap();
        // The reader/fallback race: a second close must not overwrite.
        db.update_session_end("s", 200, 1, 1, Some("connection_lost"))
            .unwrap();

        let s = &db.list_sessions(None).unwrap()[0];
        assert_eq!(s.ended_at, Some(160));
        assert_eq!(s.bytes_received, 4096);
        assert_eq!(s.frames_received, 60);
        assert_eq!(s.disconnect_reason.as_deref(), Some("auto_pause"));
    }

    #[test]
    fn control_event_logging_is_opt_in_and_fails_safe() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("test.db")).unwrap();
        db.insert_session(&sample("s", 100)).unwrap();

        // Scorecard: seeded 'false' — the writer works, the gate decides.
        assert!(!db.is_control_events_enabled(), "default must be off");
        db.record_control_event("s", "touch").unwrap();
        {
            let conn = db.conn.lock().unwrap();
            let n: i64 = conn
                .query_row("SELECT COUNT(*) FROM control_events", [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 1, "writer path works when a caller opts in");
        }

        db.set_setting("control_events_logging", "true").unwrap();
        assert!(db.is_control_events_enabled());
        db.set_setting("control_events_logging", "junk").unwrap();
        assert!(
            !db.is_control_events_enabled(),
            "corrupt value must fail safe to off"
        );
    }
}
