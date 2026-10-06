pub mod devices;
pub mod sessions;
pub mod settings;

use std::path::Path;
use std::sync::{Arc, Mutex};
use rusqlite::Connection;
use crate::error::StorageError;

pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn new<P: AsRef<Path>>(db_path: P) -> Result<Self, StorageError> {
        let conn = Connection::open(db_path)?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let init_sql = include_str!("../../migrations/001_init.sql");
        conn.execute_batch(init_sql)?;
        Ok(())
    }

    pub(crate) fn conn(&self) -> &Mutex<Connection> {
        &self.conn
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
        
        let count: i64 = conn.query_row(
            "SELECT count(*) FROM app_settings WHERE key = 'wifi_discovery_enabled'",
            [],
            |row| row.get(0),
        ).unwrap();
        
        assert_eq!(count, 1);
    }
}
