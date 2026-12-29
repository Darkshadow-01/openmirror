pub mod lan_endpoints;
pub mod paired_devices;
pub mod settings;

use crate::error::StorageError;
use rusqlite::Connection;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn new<P: AsRef<Path>>(db_path: P) -> Result<Self, StorageError> {
        let conn = Connection::open(db_path)?;
        // Wait instead of failing immediately with SQLITE_BUSY.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        for migration in [
            include_str!("../../migrations/001_init.sql"),
            include_str!("../../migrations/002_paired_devices.sql"),
            include_str!("../../migrations/003_device_permissions.sql"),
        ] {
            conn.execute_batch(migration)?;
        }
        migrate_paired_devices_video_prefs(&conn)?;
        Ok(())
    }
}

/// #101: upgrade databases created with the #91 resolution-preset schema to
/// protocol #100 video quality columns. Fresh DBs already have the new schema.
fn migrate_paired_devices_video_prefs(conn: &Connection) -> Result<(), StorageError> {
    let has_resolution: i64 = conn.query_row(
        "SELECT count(*) FROM pragma_table_info('paired_devices') \
         WHERE name = 'preferred_resolution'",
        [],
        |row| row.get(0),
    )?;
    if has_resolution == 0 {
        return Ok(());
    }
    conn.execute_batch(
        "BEGIN;
         ALTER TABLE paired_devices RENAME TO paired_devices_legacy;
         CREATE TABLE paired_devices (
             fingerprint_hex         TEXT PRIMARY KEY,
             nickname                TEXT NOT NULL,
             platform                TEXT NOT NULL,
             created_at              INTEGER NOT NULL,
             last_seen_at            INTEGER NOT NULL,
             preferred_codec         TEXT NOT NULL DEFAULT 'h264',
             preferred_max_size      INTEGER NOT NULL DEFAULT 0,
             preferred_max_fps       INTEGER NOT NULL DEFAULT 60,
             preferred_bitrate_kbps  INTEGER NOT NULL DEFAULT 16000
         );
         INSERT INTO paired_devices (
             fingerprint_hex, nickname, platform, created_at, last_seen_at,
             preferred_codec, preferred_max_size, preferred_max_fps,
             preferred_bitrate_kbps
         )
         SELECT
             fingerprint_hex, nickname, platform, created_at, last_seen_at,
             preferred_codec,
             CASE preferred_resolution
                 WHEN '1080p' THEN 1920
                 WHEN '720p' THEN 1280
                 WHEN '480p' THEN 854
                 ELSE 0
             END,
             60,
             CASE WHEN preferred_bitrate_kbps BETWEEN 1000 AND 25000
                  THEN preferred_bitrate_kbps ELSE 16000 END
         FROM paired_devices_legacy;
         DROP TABLE paired_devices_legacy;
         COMMIT;",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("test.db")).unwrap();
        assert_eq!(db.get_setting("missing").unwrap(), None);
        db.set_setting("theme", "dark").unwrap();
        assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("dark"));
    }

    #[test]
    fn init_drops_pre_cleanup_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE key_pairs (id TEXT); CREATE TABLE mirror_sessions (id TEXT);",
            )
            .unwrap();
        }
        let db = Database::new(&path).unwrap();
        let conn = db.conn.lock().unwrap();
        let legacy: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' \
                 AND name IN ('key_pairs', 'mirror_sessions')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(legacy, 0);
        let settings: i64 = conn
            .query_row("SELECT count(*) FROM app_settings", [], |r| r.get(0))
            .unwrap();
        assert_eq!(settings, 8);
    }

    #[test]
    fn get_app_settings_returns_defaults_and_recovers_from_corrupt_values() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("settings.db")).unwrap();

        let defaults = db.get_app_settings().unwrap();
        assert_eq!(defaults.theme_preference, "system");
        assert!(defaults.auto_connect_usb);
        assert_eq!(defaults.default_scale_mode, "fit");
        assert!(!defaults.auto_connect_lan);
        assert!(!defaults.usb_fallback_to_lan);
        assert!(!defaults.clipboard_sync);
        assert!(defaults.clipboard_paused);
        assert!(!defaults.notification_mirroring);
        assert!(!defaults.drag_drop_transfer);

        db.set_setting(settings::SETTING_THEME, "\"dark\"").unwrap();
        db.set_setting(settings::SETTING_AUTO_CONNECT_USB, "false")
            .unwrap();
        db.set_setting(settings::SETTING_DEFAULT_SCALE_MODE, "\"native\"")
            .unwrap();
        let updated = db.get_app_settings().unwrap();
        assert_eq!(updated.theme_preference, "dark");
        assert!(!updated.auto_connect_usb);
        assert_eq!(updated.default_scale_mode, "native");

        db.set_setting(settings::SETTING_THEME, "not-json").unwrap();
        db.set_setting(settings::SETTING_AUTO_CONNECT_USB, "\"yes\"")
            .unwrap();
        db.set_setting(settings::SETTING_DEFAULT_SCALE_MODE, "\"huge\"")
            .unwrap();
        let recovered = db.get_app_settings().unwrap();
        assert_eq!(recovered, defaults);

        db.set_setting(settings::SETTING_CLIPBOARD_SYNC, "true")
            .unwrap();
        db.set_setting(settings::SETTING_CLIPBOARD_PAUSED, "false")
            .unwrap();
        db.set_setting(settings::SETTING_DRAG_DROP_TRANSFER, "true")
            .unwrap();
        let continuity = db.get_app_settings().unwrap();
        assert!(continuity.clipboard_sync);
        assert!(!continuity.clipboard_paused);
        assert!(continuity.drag_drop_transfer);
        // Corrupt continuity keys fail safe per key without touching siblings.
        db.set_setting(settings::SETTING_CLIPBOARD_SYNC, "\"yes\"")
            .unwrap();
        let partially_corrupt = db.get_app_settings().unwrap();
        assert!(!partially_corrupt.clipboard_sync);
        assert!(!partially_corrupt.clipboard_paused);
        assert!(partially_corrupt.drag_drop_transfer);
    }

    #[test]
    fn get_app_settings_fail_safe_is_per_key() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("settings.db")).unwrap();

        // One corrupt setting must only reset that key, not valid siblings.
        db.set_setting(settings::SETTING_THEME, "\"dark\"").unwrap();
        db.set_setting(settings::SETTING_AUTO_CONNECT_USB, "not-json")
            .unwrap();
        db.set_setting(settings::SETTING_DEFAULT_SCALE_MODE, "\"native\"")
            .unwrap();
        let settings = db.get_app_settings().unwrap();
        assert_eq!(settings.theme_preference, "dark");
        assert!(settings.auto_connect_usb);
        assert_eq!(settings.default_scale_mode, "native");

        db.set_setting(settings::SETTING_THEME, "false").unwrap();
        db.set_setting(settings::SETTING_AUTO_CONNECT_USB, "false")
            .unwrap();
        db.set_setting(settings::SETTING_DEFAULT_SCALE_MODE, "\"huge\"")
            .unwrap();
        let settings = db.get_app_settings().unwrap();
        assert_eq!(settings.theme_preference, "system");
        assert!(!settings.auto_connect_usb);
        assert_eq!(settings.default_scale_mode, "fit");
    }

    #[test]
    fn validate_setting_value_covers_entire_allowlist() {
        assert_eq!(
            settings::ALLOWED_SETTING_KEYS,
            &[
                settings::SETTING_THEME,
                settings::SETTING_AUTO_CONNECT_USB,
                settings::SETTING_DEFAULT_SCALE_MODE,
                settings::SETTING_AUTO_CONNECT_LAN,
                settings::SETTING_USB_FALLBACK_TO_LAN,
                settings::SETTING_CLIPBOARD_SYNC,
                settings::SETTING_CLIPBOARD_PAUSED,
                settings::SETTING_NOTIFICATION_MIRRORING,
                settings::SETTING_DRAG_DROP_TRANSFER,
                settings::SETTING_AUDIO_FORWARDING,
                settings::SETTING_AUDIO_MUTED,
                settings::SETTING_AUDIO_VOLUME,
                settings::SETTING_AUDIO_OUTPUT_DEVICE,
                settings::SETTING_MAX_BITRATE_KBPS,
            ]
        );
        for value in ["\"system\"", "\"light\"", "\"dark\""] {
            assert_eq!(
                settings::validate_setting_value(settings::SETTING_THEME, value).unwrap(),
                value
            );
        }
        for value in ["\"fit\"", "\"native\"", "\"integer\""] {
            assert_eq!(
                settings::validate_setting_value(settings::SETTING_DEFAULT_SCALE_MODE, value)
                    .unwrap(),
                value
            );
        }
        for key in [
            settings::SETTING_AUTO_CONNECT_USB,
            settings::SETTING_AUTO_CONNECT_LAN,
            settings::SETTING_USB_FALLBACK_TO_LAN,
            settings::SETTING_CLIPBOARD_SYNC,
            settings::SETTING_CLIPBOARD_PAUSED,
            settings::SETTING_NOTIFICATION_MIRRORING,
            settings::SETTING_DRAG_DROP_TRANSFER,
        ] {
            for value in ["true", "false"] {
                assert_eq!(settings::validate_setting_value(key, value).unwrap(), value);
            }
        }

        let invalid = [
            (settings::SETTING_THEME, "\"Dark\""),
            (settings::SETTING_THEME, "\"dark\" extra"),
            (settings::SETTING_THEME, "null"),
            (settings::SETTING_THEME, "123"),
            (settings::SETTING_AUTO_CONNECT_USB, "1"),
            (settings::SETTING_AUTO_CONNECT_USB, "\"true\""),
            (settings::SETTING_AUTO_CONNECT_USB, "not-json"),
            (settings::SETTING_DEFAULT_SCALE_MODE, "\"auto\""),
            (settings::SETTING_DEFAULT_SCALE_MODE, "\"fit\" extra"),
            (settings::SETTING_DEFAULT_SCALE_MODE, "[]"),
            ("arbitrary_key", "true"),
        ];
        for (key, value) in invalid {
            assert!(
                settings::validate_setting_value(key, value).is_err(),
                "{key}={value} must be rejected"
            );
        }
    }

    #[test]
    fn validate_setting_value_enforces_allowlist_and_schema() {
        assert_eq!(
            settings::validate_setting_value(settings::SETTING_THEME, "\"light\"").unwrap(),
            "\"light\""
        );
        assert!(settings::validate_setting_value(settings::SETTING_THEME, "\"neon\"").is_err());
        assert!(
            settings::validate_setting_value(settings::SETTING_AUTO_CONNECT_USB, "true").is_ok()
        );
        assert!(settings::validate_setting_value(settings::SETTING_AUTO_CONNECT_USB, "1").is_err());
        assert!(settings::validate_setting_value(
            settings::SETTING_DEFAULT_SCALE_MODE,
            "\"integer\""
        )
        .is_ok());
        assert!(settings::validate_setting_value("unknown_key", "true").is_err());
    }
}
