pub mod devices;
pub mod sessions;
pub mod settings;

use crate::error::StorageError;
use rusqlite::Connection;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn new<P: AsRef<Path>>(db_path: P) -> Result<Self, StorageError> {
        let conn = Connection::open(db_path)?;
        // Cross-process readers (CLI export) may collide with our write
        // windows — wait instead of failing immediately with SQLITE_BUSY.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    /// G1⑥: read-only handle for consumers that must never take a write lock
    /// or run migrations — the CLI `sessions export` only queries the
    /// desktop's live `app.db` (the old `Database::new` opened it read-write
    /// and executed the init batch against it). A missing file is an error:
    /// callers check existence first (fresh install → no history → empty).
    pub fn open_read_only<P: AsRef<Path>>(db_path: P) -> Result<Self, StorageError> {
        let conn =
            Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        // A concurrent desktop write (session close, settings, audit insert)
        // would otherwise fail the export with an immediate SQLITE_BUSY —
        // wait out the short write window instead (code-reviewer 🟡).
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn init_schema(&self) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let init_sql = include_str!("../../migrations/001_init.sql");
        conn.execute_batch(init_sql)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_db_init() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test.db");
        let db = Database::new(&db_path).unwrap();
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());

        let count: i64 = conn
            .query_row(
                "SELECT count(*) FROM app_settings WHERE key = 'wifi_discovery_enabled'",
                [],
                |row| row.get(0),
            )
            .unwrap();

        assert_eq!(count, 1);
    }

    #[test]
    fn open_read_only_cannot_write_or_create() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test.db");
        Database::new(&db_path).unwrap();

        // G1⑥: the handle queries fine but every write is rejected by the
        // connection flags — the CLI export must never mutate app.db.
        let ro = Database::open_read_only(&db_path).unwrap();
        assert!(ro.get_setting("retention_days").is_ok());
        assert!(
            ro.set_setting("retention_days", "7").is_err(),
            "read-only handle must reject writes"
        );
        assert!(
            Database::open_read_only(dir.path().join("missing.db")).is_err(),
            "missing file must not open"
        );
    }
}
