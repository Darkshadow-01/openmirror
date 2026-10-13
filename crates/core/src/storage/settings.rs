use super::Database;
use crate::error::StorageError;
use rusqlite::params;

impl Database {
    pub fn get_setting(&self, key: &str) -> Result<Option<String>, StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare("SELECT value FROM app_settings WHERE key = ?1")?;
        let value = stmt.query_row(params![key], |row| row.get(0)).ok();
        Ok(value)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now]
        )?;
        Ok(())
    }

    /// Scorecard: `control_events` audit logging gate — seeded `'false'` in
    /// `001_init.sql`. Anything but the exact opt-in string (`Some("true")`)
    /// is off: fresh install, corrupt value, or unreadable store all fail
    /// safe to no logging (privacy opt-in must be explicit).
    pub fn is_control_events_enabled(&self) -> bool {
        matches!(self.get_setting("control_events_logging"), Ok(Some(v)) if v == "true")
    }
}
