use sqlx::sqlite::{SqlitePool, SqlitePoolOptions};
use sqlx::Row;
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
    
    #[allow(dead_code)] // ponytail: wire into session lifecycle when needed
    pub async fn insert_device(
        &self,
        serial: &str,
        platform: &str,
        display_name: Option<&str>,
        model: Option<&str>,
        manufacturer: Option<&str>,
        os_version: Option<&str>,
    ) -> Result<(), String> {
        sqlx::query(
            "INSERT OR REPLACE INTO devices (serial, platform, display_name, model, manufacturer, os_version, last_seen_at)
             VALUES (?, ?, ?, ?, ?, ?, datetime('now'))"
        )
        .bind(serial)
        .bind(platform)
        .bind(display_name)
        .bind(model)
        .bind(manufacturer)
        .bind(os_version)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }
    
    #[allow(dead_code)] // ponytail: wire into session lifecycle when needed
    pub async fn insert_session(
        &self,
        device_serial: &str,
        transport: &str,
    ) -> Result<i64, String> {
        let result = sqlx::query(
            "INSERT INTO mirror_sessions (device_serial, transport, connected_at)
             VALUES (?, ?, datetime('now'))"
        )
        .bind(device_serial)
        .bind(transport)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        
        Ok(result.last_insert_rowid())
    }
    
    #[allow(dead_code)] // ponytail: wire into session lifecycle when needed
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
             WHERE id = ?"
        )
        .bind(bytes_received)
        .bind(frames_received)
        .bind(session_id)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }
    
    pub async fn get_recent_sessions(&self, limit: i64) -> Result<Vec<SessionInfo>, String> {
        let rows = sqlx::query(
            "SELECT ms.id, ms.device_serial, ms.transport, ms.connected_at, ms.disconnected_at,
                    ms.bytes_received, ms.frames_received,
                    d.display_name, d.model
             FROM mirror_sessions ms
             LEFT JOIN devices d ON ms.device_serial = d.serial
             ORDER BY ms.connected_at DESC
             LIMIT ?"
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        
        let sessions = rows.into_iter().map(|row| SessionInfo {
            id: row.get("id"),
            device_serial: row.get("device_serial"),
            device_name: row.get::<Option<String>, _>("display_name")
                .or_else(|| row.get::<Option<String>, _>("model"))
                .unwrap_or_else(|| "Unknown".to_string()),
            transport: row.get("transport"),
            connected_at: row.get("connected_at"),
            disconnected_at: row.get("disconnected_at"),
            bytes_received: row.get("bytes_received"),
            frames_received: row.get("frames_received"),
        }).collect();
        
        Ok(sessions)
    }
}

#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub id: i64,
    pub device_serial: String,
    pub device_name: String,
    pub transport: String,
    pub connected_at: Option<String>,
    pub disconnected_at: Option<String>,
    pub bytes_received: Option<i64>,
    pub frames_received: Option<i64>,
}
