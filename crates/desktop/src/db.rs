use sqlx::sqlite::{SqlitePool, SqlitePoolOptions};
use std::path::PathBuf;

pub struct Database {
    pool: SqlitePool,
}

impl Database {
    pub async fn new() -> Result<Self, String> {
        let db_path = Self::db_path();

        // Ensure parent directory exists
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect(&format!("sqlite:{}?mode=rwc", db_path.display()))
            .await
            .map_err(|e| e.to_string())?;

        // Restrict DB file permissions (best-effort, Unix only)
        Self::restrict_permissions(&db_path);

        // Run migrations
        sqlx::migrate!("../core/migrations")
            .run(&pool)
            .await
            .map_err(|e| e.to_string())?;

        Ok(Self { pool })
    }

    fn db_path() -> PathBuf {
        let base = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("openmirror");
        base.join("openmirror.db")
    }

    /// Restrict DB file permissions to owner-only (Unix). Best-effort, no error return.
    fn restrict_permissions(path: &std::path::Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(path) {
                let mut perms = meta.permissions();
                perms.set_mode(0o600);
                let _ = std::fs::set_permissions(path, perms);
            }
        }
    }

    pub async fn insert_session(
        &self,
        device_serial: &str,
        transport: &str,
    ) -> Result<i64, String> {
        let result = sqlx::query(
            "INSERT INTO mirror_sessions (device_serial, transport, connected_at)
             VALUES (?, ?, datetime('now'))",
        )
        .bind(device_serial)
        .bind(transport)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        Ok(result.last_insert_rowid())
    }

    pub async fn update_session_end(
        &self,
        session_id: i64,
        bytes_received: i64,
        frames_received: i64,
    ) -> Result<(), String> {
        sqlx::query(
            "UPDATE mirror_sessions 
             SET disconnected_at = datetime('now'),
                 bytes_received = ?,
                 frames_received = ?
             WHERE id = ?",
        )
        .bind(bytes_received)
        .bind(frames_received)
        .bind(session_id)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}
