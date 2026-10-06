use rusqlite::params;
use crate::error::StorageError;
use super::Database;

#[derive(Debug, Clone)]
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
    pub recording_path: Option<String>,
}

impl Database {
    pub fn insert_session(&self, session: &MirrorSession) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO mirror_sessions (
                id, started_at, ended_at, device_id, transport, control_mode, platform, 
                session_key_fp, encryption_algo, kex_algo, codec, avg_latency_ms, 
                p95_latency_ms, peak_bitrate_kbps, avg_bitrate_kbps, bytes_received, 
                bytes_sent, frames_received, frames_dropped, disconnect_reason, 
                error_message, recording_path
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 
                ?16, ?17, ?18, ?19, ?20, ?21, ?22
            )",
            params![
                session.id, session.started_at, session.ended_at, session.device_id,
                session.transport, session.control_mode, session.platform, session.session_key_fp,
                session.encryption_algo, session.kex_algo, session.codec, session.avg_latency_ms,
                session.p95_latency_ms, session.peak_bitrate_kbps, session.avg_bitrate_kbps,
                session.bytes_received, session.bytes_sent, session.frames_received,
                session.frames_dropped, session.disconnect_reason, session.error_message,
                session.recording_path
            ]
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
                disconnect_reason = ?12, error_message = ?13, recording_path = ?14
            WHERE id = ?1",
            params![
                session.id, session.ended_at, session.codec, session.avg_latency_ms,
                session.p95_latency_ms, session.peak_bitrate_kbps, session.avg_bitrate_kbps,
                session.bytes_received, session.bytes_sent, session.frames_received,
                session.frames_dropped, session.disconnect_reason, session.error_message,
                session.recording_path
            ]
        )?;
        Ok(())
    }

    pub fn update_session_end(&self, id: &str, ended_at: i64, bytes_received: i64, frames_received: i64) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE mirror_sessions SET ended_at = ?1, bytes_received = ?2, frames_received = ?3 WHERE id = ?4",
            params![ended_at, bytes_received, frames_received, id]
        )?;
        Ok(())
    }

    pub fn update_session_end_fallback(&self, id: &str, ended_at: i64) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE mirror_sessions SET ended_at = ?1 WHERE id = ?2",
            params![ended_at, id]
        )?;
        Ok(())
    }
}
