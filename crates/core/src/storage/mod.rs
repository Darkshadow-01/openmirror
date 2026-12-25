pub mod lan_endpoints;
pub mod paired_devices;
pub mod settings;

use crate::error::StorageError;
use rusqlite::{Connection, TransactionBehavior};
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
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        run_migrations(&mut conn, &MIGRATIONS)
    }
}

type Migration = fn(&Connection) -> Result<(), StorageError>;

const MIGRATIONS: [Migration; 4] = [
    |conn| {
        conn.execute_batch(include_str!("../../migrations/001_init.sql"))?;
        Ok(())
    },
    |conn| {
        conn.execute_batch(include_str!("../../migrations/002_paired_devices.sql"))?;
        Ok(())
    },
    |conn| {
        conn.execute_batch(include_str!("../../migrations/003_device_permissions.sql"))?;
        Ok(())
    },
    migrate_paired_devices_video_prefs,
];

fn run_migrations(conn: &mut Connection, migrations: &[Migration]) -> Result<(), StorageError> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let latest = migrations.len() as i64;
    if current > latest {
        return Err(StorageError::Migration(format!(
            "database schema version {current} is newer than this binary supports (max {latest})"
        )));
    }
    for (index, migration) in migrations.iter().enumerate().skip(current.max(0) as usize) {
        let version = index as i64 + 1;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        migration(&tx)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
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
        "ALTER TABLE paired_devices RENAME TO paired_devices_legacy;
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
         DROP TABLE paired_devices_legacy;",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_version(conn: &Connection) -> i64 {
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn fresh_db_migrates_to_latest_and_reopen_preserves_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fresh.db");
        {
            let db = Database::new(&path).unwrap();
            let conn = db.conn.lock().unwrap();
            assert_eq!(user_version(&conn), 4);
            for table in [
                "app_settings",
                "lan_endpoints",
                "paired_devices",
                "session_history",
                "device_permissions",
            ] {
                let found: i64 = conn
                    .query_row(
                        "SELECT count(*) FROM sqlite_master \
                         WHERE type = 'table' AND name = ?1",
                        [table],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(found, 1, "missing shipped table {table}");
            }
            let settings: i64 = conn
                .query_row("SELECT count(*) FROM app_settings", [], |r| r.get(0))
                .unwrap();
            assert_eq!(settings, 8);
            drop(conn);
            db.set_setting("theme_preference", "\"dark\"").unwrap();
            db.upsert_paired_device("0011223344556677", "Phone", "android")
                .unwrap();
        }

        let reopened = Database::new(&path).unwrap();
        {
            let conn = reopened.conn.lock().unwrap();
            assert_eq!(user_version(&conn), 4);
        }
        assert_eq!(
            reopened.get_setting("theme_preference").unwrap().as_deref(),
            Some("\"dark\"")
        );
        assert_eq!(reopened.list_paired_devices().unwrap().len(), 1);
    }

    #[test]
    fn legacy_91_db_upgrades_to_v4_preserving_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy-91.db");
        let fp = "0011223344556677";
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(include_str!("../../migrations/001_init.sql"))
                .unwrap();
            conn.execute(
                "UPDATE app_settings SET value = '\"dark\"' \
                 WHERE key = 'theme_preference'",
                [],
            )
            .unwrap();
            conn.execute_batch(
                "CREATE TABLE paired_devices (
                    fingerprint_hex         TEXT PRIMARY KEY,
                    nickname                TEXT NOT NULL,
                    platform                TEXT NOT NULL,
                    created_at              INTEGER NOT NULL,
                    last_seen_at            INTEGER NOT NULL,
                    preferred_resolution    TEXT NOT NULL DEFAULT 'auto',
                    preferred_bitrate_kbps  INTEGER NOT NULL DEFAULT 0,
                    preferred_codec         TEXT NOT NULL DEFAULT 'h264'
                );
                INSERT INTO paired_devices VALUES
                    ('0011223344556677', 'Phone', 'android', 10, 20, '720p', 8000, 'h265');
                CREATE TABLE device_permissions (
                    fingerprint_hex     TEXT PRIMARY KEY,
                    permissions_mask    INTEGER NOT NULL DEFAULT 5
                );
                INSERT INTO device_permissions VALUES ('0011223344556677', 7);",
            )
            .unwrap();
            assert_eq!(user_version(&conn), 0);
        }

        let db = Database::new(&path).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            assert_eq!(user_version(&conn), 4);
            let legacy_col: i64 = conn
                .query_row(
                    "SELECT count(*) FROM pragma_table_info('paired_devices') \
                     WHERE name = 'preferred_resolution'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(legacy_col, 0);
        }
        let phone = db.get_paired_device(fp).unwrap().unwrap();
        assert_eq!(phone.nickname, "Phone");
        assert_eq!(phone.preferred_codec, "h265");
        assert_eq!(phone.preferred_max_size, 1280);
        assert_eq!(phone.preferred_max_fps, 60);
        assert_eq!(phone.preferred_bitrate_kbps, 8_000);
        assert_eq!(db.get_paired_device_permissions(fp).unwrap(), 7);
        assert_eq!(
            db.get_setting("theme_preference").unwrap().as_deref(),
            Some("\"dark\"")
        );
    }

    #[test]
    fn unversioned_101_db_is_stamped_v4_preserving_video_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unversioned-101.db");
        let fp = "0011223344556677";
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(include_str!("../../migrations/001_init.sql"))
                .unwrap();
            conn.execute_batch(include_str!("../../migrations/002_paired_devices.sql"))
                .unwrap();
            conn.execute_batch(include_str!("../../migrations/003_device_permissions.sql"))
                .unwrap();
            conn.execute(
                "INSERT INTO paired_devices (
                    fingerprint_hex, nickname, platform, created_at, last_seen_at,
                    preferred_codec, preferred_max_size, preferred_max_fps,
                    preferred_bitrate_kbps
                 ) VALUES (?1, 'Phone', 'android', 10, 20, 'h265', 1920, 90, 12000)",
                [fp],
            )
            .unwrap();
            assert_eq!(user_version(&conn), 0);
        }

        let db = Database::new(&path).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            assert_eq!(user_version(&conn), 4);
        }
        let phone = db.get_paired_device(fp).unwrap().unwrap();
        assert_eq!(phone.nickname, "Phone");
        assert_eq!(phone.preferred_codec, "h265");
        assert_eq!(phone.preferred_max_size, 1920);
        assert_eq!(phone.preferred_max_fps, 90);
        assert_eq!(phone.preferred_bitrate_kbps, 12_000);
    }

    #[test]
    fn newer_schema_version_is_rejected_without_mutation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("future.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE sentinel (value TEXT NOT NULL);
                 INSERT INTO sentinel VALUES ('untouched');
                 PRAGMA user_version = 5;",
            )
            .unwrap();
        }

        let err = Database::new(&path)
            .err()
            .expect("expected migration error");
        assert!(
            matches!(&err, StorageError::Migration(msg) if msg.contains("newer than this binary")),
            "unexpected error: {err}"
        );
        let conn = Connection::open(&path).unwrap();
        assert_eq!(user_version(&conn), 5);
        let sentinel: String = conn
            .query_row("SELECT value FROM sentinel", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sentinel, "untouched");
        let tables: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master \
                 WHERE type = 'table' AND name IN ('app_settings', 'paired_devices')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0);
    }

    fn fail_after_write(conn: &Connection) -> Result<(), StorageError> {
        conn.execute_batch(
            "CREATE TABLE injected (value TEXT NOT NULL);
             INSERT INTO injected VALUES ('partial');",
        )?;
        Err(StorageError::Migration("injected failure".into()))
    }

    #[test]
    fn failed_migration_rolls_back_and_retry_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("retry.db");
        {
            let mut conn = Connection::open(&path).unwrap();
            run_migrations(&mut conn, &MIGRATIONS[..1]).unwrap();
            conn.execute(
                "UPDATE app_settings SET value = '\"dark\"' \
                 WHERE key = 'theme_preference'",
                [],
            )
            .unwrap();

            // Version 1 is already applied, so index 0 is skipped and the
            // injected failing migration runs as version 2.
            let failing = [MIGRATIONS[0], fail_after_write];
            let err = run_migrations(&mut conn, &failing).unwrap_err();
            assert!(matches!(err, StorageError::Migration(_)));
            assert_eq!(user_version(&conn), 1);
            let injected: i64 = conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master \
                     WHERE type = 'table' AND name = 'injected'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(injected, 0);
            let theme: String = conn
                .query_row(
                    "SELECT value FROM app_settings WHERE key = 'theme_preference'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(theme, "\"dark\"");
        }

        let db = Database::new(&path).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            assert_eq!(user_version(&conn), 4);
            let injected: i64 = conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master \
                     WHERE type = 'table' AND name = 'injected'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(injected, 0);
        }
        assert_eq!(
            db.get_setting("theme_preference").unwrap().as_deref(),
            Some("\"dark\"")
        );
    }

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
