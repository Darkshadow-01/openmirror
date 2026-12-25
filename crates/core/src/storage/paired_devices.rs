// Persistent paired-device registry + local session history (#91).
// Metadata only: peer public keys live in the OS keychain
// (`discovery::pairing`), never here. Every write validates and fails closed;
// corrupt rows are skipped on list and error on get.

use super::Database;
use crate::discovery::{is_discovery_fingerprint, Platform};
use crate::error::StorageError;
use crate::protocol::continuity::{
    CAPABILITY_CONTROL, CAPABILITY_VIDEO, KNOWN_CAPABILITIES,
};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const MAX_NICKNAME_BYTES: usize = 64;
pub const ALLOWED_CODECS: &[&str] = &["h264", "h265"];
pub const ALLOWED_TRANSPORTS: &[&str] = &["usb", "lan"];
pub const MAX_SESSION_HISTORY: usize = 500;
/// Screen + control stay on for a new pairing; clipboard, notifications, file
/// transfer and audio are sensitive and default off (#92).
pub const DEFAULT_DEVICE_PERMISSIONS: u32 = CAPABILITY_VIDEO | CAPABILITY_CONTROL;
pub const DEFAULT_MAX_FPS: u16 = 60;
pub const DEFAULT_BITRATE_KBPS: u32 = 16_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PairedDevice {
    pub fingerprint_hex: String,
    pub nickname: String,
    pub platform: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub preferred_codec: String,
    pub preferred_max_size: u32,
    pub preferred_max_fps: u16,
    pub preferred_bitrate_kbps: u32,
    pub permissions_mask: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SessionHistoryEntry {
    pub id: i64,
    pub device_id: String,
    pub transport: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub disconnect_reason: Option<String>,
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub fn validate_nickname(nickname: &str) -> Result<String, StorageError> {
    let trimmed = nickname.trim();
    if trimmed.is_empty() {
        return Err(StorageError::InvalidData(
            "nickname must not be empty".into(),
        ));
    }
    if trimmed.len() > MAX_NICKNAME_BYTES {
        return Err(StorageError::InvalidData("nickname is too long".into()));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(StorageError::InvalidData(
            "nickname must not contain control characters".into(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_platform(platform: &str) -> Result<String, StorageError> {
    Platform::parse(platform)
        .map(|p| p.as_str().to_string())
        .ok_or_else(|| StorageError::InvalidData("unknown platform".into()))
}

pub fn validate_prefs(
    codec: &str,
    max_size: u32,
    max_fps: u16,
    bitrate_kbps: u32,
) -> Result<(), StorageError> {
    use crate::protocol::continuity::{
        ABR_MAX_BITRATE_KBPS, ABR_MIN_BITRATE_KBPS, VIDEO_MAX_DIMENSION, VIDEO_MAX_FPS,
        VIDEO_MIN_MAX_SIZE,
    };
    if !ALLOWED_CODECS.contains(&codec) {
        return Err(StorageError::InvalidData("unknown codec".into()));
    }
    if max_size != 0 && !(VIDEO_MIN_MAX_SIZE..=VIDEO_MAX_DIMENSION).contains(&max_size) {
        return Err(StorageError::InvalidData("max_size out of range".into()));
    }
    if !(1..=VIDEO_MAX_FPS).contains(&max_fps) {
        return Err(StorageError::InvalidData("max_fps out of range".into()));
    }
    if !(ABR_MIN_BITRATE_KBPS..=ABR_MAX_BITRATE_KBPS).contains(&bitrate_kbps) {
        return Err(StorageError::InvalidData("bitrate out of range".into()));
    }
    Ok(())
}

fn validate_fingerprint(fingerprint_hex: &str) -> Result<(), StorageError> {
    if !is_discovery_fingerprint(fingerprint_hex) {
        return Err(StorageError::InvalidData(
            "fingerprint must be 16 lowercase hex chars".into(),
        ));
    }
    Ok(())
}

pub fn validate_permissions(mask: u32) -> Result<(), StorageError> {
    if mask & !KNOWN_CAPABILITIES != 0 {
        return Err(StorageError::InvalidData(
            "unknown capability in permissions mask".into(),
        ));
    }
    Ok(())
}

struct RawRow {
    fingerprint_hex: String,
    nickname: String,
    platform: String,
    created_at: i64,
    last_seen_at: i64,
    preferred_codec: String,
    preferred_max_size: i64,
    preferred_max_fps: i64,
    preferred_bitrate_kbps: i64,
    permissions_mask: i64,
}

impl RawRow {
    fn into_device(self) -> Result<PairedDevice, StorageError> {
        let platform = validate_platform(&self.platform)?;
        let nickname = validate_nickname(&self.nickname)?;
        let max_size = u32::try_from(self.preferred_max_size)
            .map_err(|_| StorageError::InvalidData("max_size out of range".into()))?;
        let max_fps = u16::try_from(self.preferred_max_fps)
            .map_err(|_| StorageError::InvalidData("max_fps out of range".into()))?;
        let bitrate = u32::try_from(self.preferred_bitrate_kbps)
            .map_err(|_| StorageError::InvalidData("bitrate out of range".into()))?;
        validate_prefs(&self.preferred_codec, max_size, max_fps, bitrate)?;
        let permissions_mask = u32::try_from(self.permissions_mask)
            .map_err(|_| StorageError::InvalidData("permissions out of range".into()))?;
        validate_permissions(permissions_mask)?;
        Ok(PairedDevice {
            fingerprint_hex: self.fingerprint_hex,
            nickname,
            platform,
            created_at: self.created_at,
            last_seen_at: self.last_seen_at,
            preferred_codec: self.preferred_codec,
            preferred_max_size: max_size,
            preferred_max_fps: max_fps,
            preferred_bitrate_kbps: bitrate,
            permissions_mask,
        })
    }
}

fn row_to_raw(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawRow> {
    Ok(RawRow {
        fingerprint_hex: row.get(0)?,
        nickname: row.get(1)?,
        platform: row.get(2)?,
        created_at: row.get(3)?,
        last_seen_at: row.get(4)?,
        preferred_codec: row.get(5)?,
        preferred_max_size: row.get(6)?,
        preferred_max_fps: row.get(7)?,
        preferred_bitrate_kbps: row.get(8)?,
        permissions_mask: row.get(9)?,
    })
}

const SELECT_DEVICE: &str = "SELECT p.fingerprint_hex, p.nickname, p.platform, p.created_at, \
    p.last_seen_at, p.preferred_codec, p.preferred_max_size, p.preferred_max_fps, \
    p.preferred_bitrate_kbps, COALESCE(d.permissions_mask, 5) FROM paired_devices p \
    LEFT JOIN device_permissions d ON d.fingerprint_hex = p.fingerprint_hex";

fn row_to_history(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionHistoryEntry> {
    Ok(SessionHistoryEntry {
        id: row.get(0)?,
        device_id: row.get(1)?,
        transport: row.get(2)?,
        started_at: row.get(3)?,
        ended_at: row.get(4)?,
        disconnect_reason: row.get(5)?,
    })
}

impl Database {
    /// Register a trusted paired LAN device, or refresh `last_seen_at` for an
    /// existing one without overwriting the user's nickname.
    pub fn upsert_paired_device(
        &self,
        fingerprint_hex: &str,
        nickname: &str,
        platform: &str,
    ) -> Result<PairedDevice, StorageError> {
        validate_fingerprint(fingerprint_hex)?;
        let nickname = validate_nickname(nickname)?;
        let platform = validate_platform(platform)?;
        let now = now_millis();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO paired_devices
                (fingerprint_hex, nickname, platform, created_at, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(fingerprint_hex) DO UPDATE SET
                platform = excluded.platform,
                last_seen_at = excluded.last_seen_at",
            params![fingerprint_hex, nickname, platform, now],
        )?;
        let row = conn
            .query_row(
                &format!("{SELECT_DEVICE} WHERE p.fingerprint_hex = ?1"),
                params![fingerprint_hex],
                row_to_raw,
            )
            .optional()?
            .ok_or_else(|| StorageError::NotFound(fingerprint_hex.to_string()))?;
        row.into_device()
    }

    /// All paired devices, most recently seen first. Corrupt rows are skipped
    /// with a warning so one bad row cannot hide the rest.
    pub fn list_paired_devices(&self) -> Result<Vec<PairedDevice>, StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(&format!(
            "{SELECT_DEVICE} ORDER BY last_seen_at DESC, nickname ASC"
        ))?;
        let rows = stmt.query_map([], row_to_raw)?;
        let mut devices = Vec::new();
        for row in rows {
            match row {
                Ok(raw) => match raw.into_device() {
                    Ok(device) => devices.push(device),
                    Err(e) => tracing::warn!("skipping corrupt paired_devices row: {e}"),
                },
                Err(e) => tracing::warn!("skipping unreadable paired_devices row: {e}"),
            }
        }
        Ok(devices)
    }

    /// Read one paired device. A corrupt row is an error, not `None`.
    pub fn get_paired_device(
        &self,
        fingerprint_hex: &str,
    ) -> Result<Option<PairedDevice>, StorageError> {
        validate_fingerprint(fingerprint_hex)?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let row = conn
            .query_row(
                &format!("{SELECT_DEVICE} WHERE p.fingerprint_hex = ?1"),
                params![fingerprint_hex],
                row_to_raw,
            )
            .optional()?;
        row.map(RawRow::into_device).transpose()
    }

    /// Rename a paired device. Unknown fingerprints are `NotFound`.
    pub fn rename_paired_device(
        &self,
        fingerprint_hex: &str,
        nickname: &str,
    ) -> Result<PairedDevice, StorageError> {
        validate_fingerprint(fingerprint_hex)?;
        let nickname = validate_nickname(nickname)?;
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let updated = conn.execute(
                "UPDATE paired_devices SET nickname = ?2 WHERE fingerprint_hex = ?1",
                params![fingerprint_hex, nickname],
            )?;
            if updated == 0 {
                return Err(StorageError::NotFound(fingerprint_hex.to_string()));
            }
        }
        self.get_paired_device(fingerprint_hex)?
            .ok_or_else(|| StorageError::NotFound(fingerprint_hex.to_string()))
    }

    /// Update a paired device's protocol #100 video quality preferences.
    pub fn set_paired_device_prefs(
        &self,
        fingerprint_hex: &str,
        codec: &str,
        max_size: u32,
        max_fps: u16,
        bitrate_kbps: u32,
    ) -> Result<PairedDevice, StorageError> {
        validate_fingerprint(fingerprint_hex)?;
        validate_prefs(codec, max_size, max_fps, bitrate_kbps)?;
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let updated = conn.execute(
                "UPDATE paired_devices SET preferred_codec = ?2, \
                 preferred_max_size = ?3, preferred_max_fps = ?4, \
                 preferred_bitrate_kbps = ?5 WHERE fingerprint_hex = ?1",
                params![fingerprint_hex, codec, max_size, max_fps, bitrate_kbps],
            )?;
            if updated == 0 {
                return Err(StorageError::NotFound(fingerprint_hex.to_string()));
            }
        }
        self.get_paired_device(fingerprint_hex)?
            .ok_or_else(|| StorageError::NotFound(fingerprint_hex.to_string()))
    }

    /// Current permissions mask for a device; an unpaired/default device gets
    /// the safe defaults (sensitive capabilities off).
    pub fn get_paired_device_permissions(
        &self,
        fingerprint_hex: &str,
    ) -> Result<u32, StorageError> {
        validate_fingerprint(fingerprint_hex)?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let stored: Option<i64> = conn
            .query_row(
                "SELECT permissions_mask FROM device_permissions WHERE fingerprint_hex = ?1",
                params![fingerprint_hex],
                |row| row.get(0),
            )
            .optional()?;
        match stored {
            Some(raw) => {
                let mask = u32::try_from(raw)
                    .map_err(|_| StorageError::InvalidData("permissions out of range".into()))?;
                validate_permissions(mask)?;
                Ok(mask)
            }
            None => Ok(DEFAULT_DEVICE_PERMISSIONS),
        }
    }

    /// Replace a paired device's feature switches. Unknown fingerprints are
    /// `NotFound`; unknown capability bits fail closed.
    pub fn set_paired_device_permissions(
        &self,
        fingerprint_hex: &str,
        permissions_mask: u32,
    ) -> Result<PairedDevice, StorageError> {
        validate_fingerprint(fingerprint_hex)?;
        validate_permissions(permissions_mask)?;
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let exists = conn
                .query_row(
                    "SELECT 1 FROM paired_devices WHERE fingerprint_hex = ?1",
                    params![fingerprint_hex],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if !exists {
                return Err(StorageError::NotFound(fingerprint_hex.to_string()));
            }
            conn.execute(
                "INSERT INTO device_permissions (fingerprint_hex, permissions_mask) \
                 VALUES (?1, ?2) ON CONFLICT(fingerprint_hex) DO UPDATE SET \
                 permissions_mask = excluded.permissions_mask",
                params![fingerprint_hex, permissions_mask],
            )?;
        }
        self.get_paired_device(fingerprint_hex)?
            .ok_or_else(|| StorageError::NotFound(fingerprint_hex.to_string()))
    }

    /// Forget a paired device (metadata only — trust pins are revoked by the
    /// caller in the OS keychain). Session history is retained.
    pub fn delete_paired_device(&self, fingerprint_hex: &str) -> Result<bool, StorageError> {
        validate_fingerprint(fingerprint_hex)?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let deleted = conn.execute(
            "DELETE FROM paired_devices WHERE fingerprint_hex = ?1",
            params![fingerprint_hex],
        )?;
        conn.execute(
            "DELETE FROM device_permissions WHERE fingerprint_hex = ?1",
            params![fingerprint_hex],
        )?;
        Ok(deleted > 0)
    }

    /// Start a local session-history row. Any still-open rows for the same
    /// device are closed first (crash/replacement recovery).
    pub fn record_session_start(
        &self,
        device_id: &str,
        transport: &str,
    ) -> Result<i64, StorageError> {
        if device_id.trim().is_empty() || device_id.len() > 128 {
            return Err(StorageError::InvalidData("invalid device id".into()));
        }
        if !ALLOWED_TRANSPORTS.contains(&transport) {
            return Err(StorageError::InvalidData("unknown transport".into()));
        }
        let now = now_millis();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE session_history SET ended_at = ?2, disconnect_reason = 'replaced' \
             WHERE device_id = ?1 AND ended_at IS NULL",
            params![device_id, now],
        )?;
        conn.execute(
            "INSERT INTO session_history (device_id, transport, started_at) \
             VALUES (?1, ?2, ?3)",
            params![device_id, transport, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Close every open session-history row for a device.
    pub fn close_open_session(&self, device_id: &str, reason: &str) -> Result<usize, StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let closed = conn.execute(
            "UPDATE session_history SET ended_at = ?2, disconnect_reason = ?3 \
             WHERE device_id = ?1 AND ended_at IS NULL",
            params![device_id, now_millis(), reason],
        )?;
        Ok(closed)
    }

    /// Close every open session-history row (explicit stop / disconnect).
    pub fn close_all_open_sessions(&self, reason: &str) -> Result<usize, StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let closed = conn.execute(
            "UPDATE session_history SET ended_at = ?1, disconnect_reason = ?2 \
             WHERE ended_at IS NULL",
            params![now_millis(), reason],
        )?;
        Ok(closed)
    }

    /// Recent local session history, newest first (bounded).
    pub fn list_session_history(
        &self,
        limit: usize,
    ) -> Result<Vec<SessionHistoryEntry>, StorageError> {
        let limit = limit.clamp(1, MAX_SESSION_HISTORY) as i64;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT id, device_id, transport, started_at, ended_at, disconnect_reason \
             FROM session_history ORDER BY started_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], row_to_history)?;
        let mut entries = Vec::new();
        for row in rows {
            match row {
                Ok(entry) if ALLOWED_TRANSPORTS.contains(&entry.transport.as_str()) => {
                    entries.push(entry)
                }
                Ok(_) => tracing::warn!("skipping corrupt session_history row: unknown transport"),
                Err(e) => tracing::warn!("skipping unreadable session_history row: {e}"),
            }
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::continuity::{
        CAPABILITY_AUDIO, CAPABILITY_CLIPBOARD, CAPABILITY_FILE_TRANSFER, CAPABILITY_NOTIFICATIONS,
    };

    const FP: &str = "0011223344556677";
    const FP2: &str = "8899aabbccddeeff";

    #[test]
    fn paired_device_survives_reopen_with_metadata_and_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paired.db");
        let created = {
            let db = Database::new(&path).unwrap();
            let device = db
                .upsert_paired_device(FP, "  Pixel 8  ", "android")
                .unwrap();
            assert_eq!(device.nickname, "Pixel 8");
            assert_eq!(device.platform, "android");
            assert_eq!(device.preferred_codec, "h264");
            assert_eq!(device.preferred_max_size, 0);
            assert_eq!(device.preferred_max_fps, DEFAULT_MAX_FPS);
            assert_eq!(device.preferred_bitrate_kbps, DEFAULT_BITRATE_KBPS);
            assert_eq!(device.permissions_mask, DEFAULT_DEVICE_PERMISSIONS);
            assert_eq!(device.permissions_mask & CAPABILITY_VIDEO, CAPABILITY_VIDEO);
            assert_eq!(device.permissions_mask & CAPABILITY_CONTROL, CAPABILITY_CONTROL);
            assert_eq!(device.permissions_mask & CAPABILITY_CLIPBOARD, 0);
            assert_eq!(device.permissions_mask & CAPABILITY_NOTIFICATIONS, 0);
            assert_eq!(device.permissions_mask & CAPABILITY_FILE_TRANSFER, 0);
            assert_eq!(device.permissions_mask & CAPABILITY_AUDIO, 0);
            assert!(device.created_at > 0);
            assert_eq!(device.created_at, device.last_seen_at);
            db.set_paired_device_prefs(FP, "h265", 1280, 30, 8_000)
                .unwrap();
            device
        };
        // Restart: a new Database over the same file sees the device.
        let db = Database::new(&path).unwrap();
        let devices = db.list_paired_devices().unwrap();
        assert_eq!(devices.len(), 1);
        let device = &devices[0];
        assert_eq!(device.fingerprint_hex, FP);
        assert_eq!(device.nickname, "Pixel 8");
        assert_eq!(device.platform, "android");
        assert_eq!(device.preferred_codec, "h265");
        assert_eq!(device.preferred_max_size, 1280);
        assert_eq!(device.preferred_max_fps, 30);
        assert_eq!(device.preferred_bitrate_kbps, 8_000);
        assert_eq!(device.created_at, created.created_at);
        assert_eq!(device.last_seen_at, created.last_seen_at);
    }

    #[test]
    fn upsert_refreshes_last_seen_without_overwriting_nickname() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("paired.db")).unwrap();
        db.upsert_paired_device(FP, "My Phone", "android").unwrap();
        db.rename_paired_device(FP, "Work Phone").unwrap();
        let touched = db
            .upsert_paired_device(FP, "Discovery Label", "android")
            .unwrap();
        assert_eq!(touched.nickname, "Work Phone");
        assert_eq!(db.list_paired_devices().unwrap().len(), 1);
    }

    #[test]
    fn rename_and_prefs_validate_and_reject_unknown_devices() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("paired.db")).unwrap();
        db.upsert_paired_device(FP, "Phone", "android").unwrap();

        let renamed = db.rename_paired_device(FP, "  Living Room  ").unwrap();
        assert_eq!(renamed.nickname, "Living Room");

        for bad in ["", "   ", "a\nb", &"x".repeat(MAX_NICKNAME_BYTES + 1)] {
            assert!(db.rename_paired_device(FP, bad).is_err(), "{bad:?}");
        }
        assert!(matches!(
            db.rename_paired_device(FP2, "Ghost"),
            Err(StorageError::NotFound(_))
        ));
        assert!(matches!(
            db.set_paired_device_prefs(FP2, "h264", 0, 60, 16_000),
            Err(StorageError::NotFound(_))
        ));
        for (codec, max_size, max_fps, bitrate) in [
            ("vp9", 0, 60, 16_000),
            ("h264", 63, 60, 16_000),
            ("h264", 8_193, 60, 16_000),
            ("h264", 0, 0, 16_000),
            ("h264", 0, 121, 16_000),
            ("h264", 0, 60, 999),
            ("h264", 0, 60, 25_001),
        ] {
            assert!(
                db.set_paired_device_prefs(FP, codec, max_size, max_fps, bitrate)
                    .is_err(),
                "{codec} {max_size} {max_fps} {bitrate}"
            );
        }
        // Valid boundary values are accepted.
        db.set_paired_device_prefs(FP, "h264", 64, 1, 1_000)
            .unwrap();
        db.set_paired_device_prefs(FP, "h265", 8_192, 120, 25_000)
            .unwrap();
        // Device and settings remain untouched after rejected writes.
        let stored = db.get_paired_device(FP).unwrap().unwrap();
        assert_eq!(stored.nickname, "Living Room");
        assert_eq!(stored.preferred_codec, "h265");
        assert_eq!(stored.preferred_max_size, 8_192);
        assert_eq!(stored.preferred_max_fps, 120);
        assert_eq!(stored.preferred_bitrate_kbps, 25_000);

        assert!(db
            .upsert_paired_device("not-hex", "Phone", "android")
            .is_err());
        assert!(db.upsert_paired_device(FP, "Phone", "windows").is_err());
    }

    #[test]
    fn forget_removes_device_but_keeps_session_history() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("paired.db")).unwrap();
        db.upsert_paired_device(FP, "Phone", "android").unwrap();
        let id = db.record_session_start(FP, "lan").unwrap();
        db.close_open_session(FP, "user_stop").unwrap();

        assert!(db.delete_paired_device(FP).unwrap());
        assert!(!db.delete_paired_device(FP).unwrap());
        assert!(db.get_paired_device(FP).unwrap().is_none());
        assert!(db.list_paired_devices().unwrap().is_empty());

        let history = db.list_session_history(10).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].id, id);
        assert_eq!(history[0].device_id, FP);
        assert_eq!(history[0].transport, "lan");
        assert!(history[0].ended_at.is_some());
        assert_eq!(history[0].disconnect_reason.as_deref(), Some("user_stop"));
    }

    #[test]
    fn session_history_tracks_open_close_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("history.db")).unwrap();

        let first = db.record_session_start("SERIAL1", "usb").unwrap();
        let open = db.list_session_history(10).unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].ended_at, None);

        // A new session for the same device closes the stale open row.
        let second = db.record_session_start("SERIAL1", "usb").unwrap();
        assert_ne!(first, second);
        let history = db.list_session_history(10).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].id, second);
        assert_eq!(history[0].ended_at, None);
        assert_eq!(history[1].id, first);
        assert_eq!(history[1].disconnect_reason.as_deref(), Some("replaced"));

        assert_eq!(db.close_open_session("SERIAL1", "user_stop").unwrap(), 1);
        assert_eq!(db.close_open_session("SERIAL1", "user_stop").unwrap(), 0);
        let closed = db.list_session_history(10).unwrap();
        assert!(closed[0].ended_at.is_some());
        assert_eq!(closed[0].disconnect_reason.as_deref(), Some("user_stop"));

        db.record_session_start(FP, "lan").unwrap();
        assert_eq!(db.close_all_open_sessions("connection_lost").unwrap(), 1);
        assert!(db
            .list_session_history(10)
            .unwrap()
            .iter()
            .all(|e| e.ended_at.is_some()));

        // Limit is bounded and newest-first.
        assert_eq!(db.list_session_history(1).unwrap().len(), 1);
        assert_eq!(db.list_session_history(0).unwrap().len(), 1);
        assert!(db.record_session_start("SERIAL1", "wan").is_err());
        assert!(db.record_session_start("", "usb").is_err());
    }

    #[test]
    fn corrupt_rows_are_skipped_on_list_and_error_on_get() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("corrupt.db")).unwrap();
        db.upsert_paired_device(FP, "Good Phone", "android")
            .unwrap();
        {
            let conn = db.conn.lock().unwrap();
            // Invalid platform + invalid prefs + wrong SQLite type in bitrate.
            conn.execute(
                "INSERT INTO paired_devices (fingerprint_hex, nickname, platform, created_at, \
                 last_seen_at) VALUES (?1, 'Bad', 'windows', 1, 1)",
                params![FP2],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO paired_devices (fingerprint_hex, nickname, platform, created_at, \
                 last_seen_at, preferred_max_size, preferred_max_fps, preferred_codec) \
                 VALUES ('1122334455667788', 'Bad2', 'android', 1, 1, 63, 60, 'h264')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO paired_devices (fingerprint_hex, nickname, platform, created_at, \
                 last_seen_at, preferred_max_fps) \
                 VALUES ('33445566778899aa', 'Bad4', 'android', 1, 1, 121)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO paired_devices (fingerprint_hex, nickname, platform, created_at, \
                 last_seen_at, preferred_bitrate_kbps) \
                 VALUES ('2233445566778899', 'Bad3', 'android', 1, 1, 'not-a-number')",
                [],
            )
            .unwrap();
            // Corrupt session history row (unknown transport).
            conn.execute(
                "INSERT INTO session_history (device_id, transport, started_at) \
                 VALUES (?1, 'wan', 1)",
                params![FP],
            )
            .unwrap();
        }
        let devices = db.list_paired_devices().unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].fingerprint_hex, FP);
        assert_eq!(devices[0].nickname, "Good Phone");

        // Reading a corrupt row directly is an error, not silently dropped.
        assert!(db.get_paired_device(FP2).is_err());
        assert!(db.get_paired_device("1122334455667788").is_err());
        assert!(db.get_paired_device("33445566778899aa").is_err());
        assert!(db.get_paired_device("2233445566778899").is_err());

        let id = db.record_session_start(FP, "lan").unwrap();
        let history = db.list_session_history(10).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].id, id);
    }

    #[test]
    fn legacy_database_upgrades_without_losing_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(include_str!("../../migrations/001_init.sql"))
                .unwrap();
            conn.execute(
                "UPDATE app_settings SET value = '\"dark\"' WHERE key = 'theme_preference'",
                [],
            )
            .unwrap();
        }
        let db = Database::new(&path).unwrap();
        assert_eq!(
            db.get_setting("theme_preference").unwrap().as_deref(),
            Some("\"dark\"")
        );
        db.upsert_paired_device(FP, "Phone", "android").unwrap();
        db.record_session_start(FP, "lan").unwrap();
        assert_eq!(db.list_paired_devices().unwrap().len(), 1);
        assert_eq!(db.list_session_history(10).unwrap().len(), 1);
    }

    #[test]
    fn device_permissions_persist_change_and_reset_on_forget() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("permissions.db");
        {
            let db = Database::new(&path).unwrap();
            db.upsert_paired_device(FP, "Phone", "android").unwrap();
            assert_eq!(
                db.get_paired_device_permissions(FP).unwrap(),
                DEFAULT_DEVICE_PERMISSIONS
            );
            let mask = KNOWN_CAPABILITIES & !CAPABILITY_AUDIO;
            let updated = db.set_paired_device_permissions(FP, mask).unwrap();
            assert_eq!(updated.permissions_mask, mask);
            assert!(matches!(
                db.set_paired_device_permissions(FP2, mask).unwrap_err(),
                StorageError::NotFound(_)
            ));
            assert!(db
                .set_paired_device_permissions(FP, 1 << 30)
                .is_err());
            assert_eq!(
                db.get_paired_device_permissions(FP).unwrap(),
                mask,
                "rejected write must not overwrite stored permissions"
            );
        }
        let db = Database::new(&path).unwrap();
        assert_eq!(
            db.get_paired_device(FP).unwrap().unwrap().permissions_mask,
            KNOWN_CAPABILITIES & !CAPABILITY_AUDIO
        );
        assert!(db.delete_paired_device(FP).unwrap());
        assert_eq!(
            db.get_paired_device_permissions(FP).unwrap(),
            DEFAULT_DEVICE_PERMISSIONS
        );
        let re_paired = db.upsert_paired_device(FP, "Phone", "android").unwrap();
        assert_eq!(re_paired.permissions_mask, DEFAULT_DEVICE_PERMISSIONS);
        let conn = db.conn.lock().unwrap();
        let count: i64 = conn
            .query_row("SELECT count(*) FROM device_permissions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn corrupt_permission_rows_are_skipped_on_list_and_error_on_get() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("bad-permissions.db")).unwrap();
        db.upsert_paired_device(FP, "Good Phone", "android").unwrap();
        db.upsert_paired_device(FP2, "Bad Phone", "android").unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO device_permissions (fingerprint_hex, permissions_mask) \
                 VALUES (?1, 1073741824)",
                params![FP2],
            )
            .unwrap();
        }
        let list = db.list_paired_devices().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].fingerprint_hex, FP);
        assert!(db.get_paired_device(FP2).is_err());
        assert!(db.get_paired_device_permissions(FP2).is_err());
    }

    #[test]
    fn legacy_91_schema_migrates_video_prefs_without_data_loss() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy-paired.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE paired_devices (
                    fingerprint_hex        TEXT PRIMARY KEY,
                    nickname               TEXT NOT NULL,
                    platform               TEXT NOT NULL,
                    created_at             INTEGER NOT NULL,
                    last_seen_at           INTEGER NOT NULL,
                    preferred_resolution   TEXT NOT NULL DEFAULT 'auto',
                    preferred_bitrate_kbps INTEGER NOT NULL DEFAULT 0,
                    preferred_codec        TEXT NOT NULL DEFAULT 'h264'
                );
                INSERT INTO paired_devices VALUES
                    ('0011223344556677', 'Phone', 'android', 10, 20, '720p', 8000, 'h265'),
                    ('8899aabbccddeeff', 'Tablet', 'android', 11, 21, 'auto', 0, 'h264'),
                    ('1122334455667788', 'Odd', 'android', 12, 22, '8k', 99999, 'vp9');",
            )
            .unwrap();
        }
        let db = Database::new(&path).unwrap();
        let phone = db.get_paired_device(FP).unwrap().unwrap();
        assert_eq!(phone.nickname, "Phone");
        assert_eq!(phone.preferred_codec, "h265");
        assert_eq!(phone.preferred_max_size, 1280);
        assert_eq!(phone.preferred_max_fps, 60);
        assert_eq!(phone.preferred_bitrate_kbps, 8_000);
        let tablet = db.get_paired_device(FP2).unwrap().unwrap();
        assert_eq!(tablet.preferred_codec, "h264");
        assert_eq!(tablet.preferred_max_size, 0);
        assert_eq!(tablet.preferred_max_fps, 60);
        assert_eq!(tablet.preferred_bitrate_kbps, 16_000);
        // Corrupt legacy rows (unknown codec) are migrated with valid ranges
        // and remain rejected on direct read.
        assert!(db.get_paired_device("1122334455667788").is_err());
        // Re-opening is idempotent and keeps migrated values.
        let reopened = Database::new(&path).unwrap();
        assert_eq!(
            reopened.get_paired_device(FP).unwrap().unwrap(),
            phone
        );
        let conn = reopened.conn.lock().unwrap();
        let legacy: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' \
                 AND name = 'paired_devices_legacy'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(legacy, 0);
    }

    #[test]
    fn schema_stores_no_secret_columns() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("schema.db")).unwrap();
        let conn = db.conn.lock().unwrap();
        let columns = |table: &str| -> Vec<String> {
            let mut stmt = conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .unwrap();
            stmt.query_map([], |row| row.get::<_, String>(1))
                .unwrap()
                .map(|c| c.unwrap())
                .collect()
        };
        let paired = columns("paired_devices");
        assert_eq!(
            paired,
            vec![
                "fingerprint_hex",
                "nickname",
                "platform",
                "created_at",
                "last_seen_at",
                "preferred_codec",
                "preferred_max_size",
                "preferred_max_fps",
                "preferred_bitrate_kbps",
            ]
        );
        let history = columns("session_history");
        assert_eq!(
            history,
            vec![
                "id",
                "device_id",
                "transport",
                "started_at",
                "ended_at",
                "disconnect_reason",
            ]
        );
        let permissions = columns("device_permissions");
        assert_eq!(permissions, vec!["fingerprint_hex", "permissions_mask"]);
        for column in paired
            .iter()
            .chain(history.iter())
            .chain(permissions.iter())
        {
            let lower = column.to_ascii_lowercase();
            for banned in ["key", "secret", "clipboard", "token", "pin", "text"] {
                assert!(
                    !lower.contains(banned),
                    "unexpected secret-like column {column}"
                );
            }
        }
    }
}
