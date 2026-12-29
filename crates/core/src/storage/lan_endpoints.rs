// Saved LAN endpoints (PHASE_2 §1 / #65). Discovery metadata only: the peer's
// pinned public key lives in the OS keychain (`discovery::pairing`), never in
// SQLite. Every write validates the endpoint and fails closed.

use super::Database;
use crate::discovery::{is_discovery_fingerprint, LanEndpoint, Platform};
use crate::error::StorageError;
use rusqlite::{params, OptionalExtension};

struct RawRow {
    fingerprint_hex: String,
    label: String,
    platform: String,
    capabilities: i64,
    host: String,
    port: i64,
}

impl RawRow {
    fn into_endpoint(self) -> Result<LanEndpoint, StorageError> {
        let platform = Platform::parse(&self.platform)
            .ok_or_else(|| StorageError::InvalidData("unknown LAN platform".into()))?;
        let capabilities = u32::try_from(self.capabilities)
            .map_err(|_| StorageError::InvalidData("capabilities out of range".into()))?;
        let port = u16::try_from(self.port)
            .map_err(|_| StorageError::InvalidData("port out of range".into()))?;
        let endpoint = LanEndpoint {
            fingerprint_hex: self.fingerprint_hex,
            label: self.label,
            platform,
            capabilities,
            host: self.host,
            port,
        };
        endpoint
            .validate()
            .map_err(|e| StorageError::InvalidData(e.to_string()))?;
        Ok(endpoint)
    }
}

fn row_to_raw(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawRow> {
    Ok(RawRow {
        fingerprint_hex: row.get(0)?,
        label: row.get(1)?,
        platform: row.get(2)?,
        capabilities: row.get(3)?,
        host: row.get(4)?,
        port: row.get(5)?,
    })
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

impl Database {
    /// Insert or refresh a discovered endpoint (keyed by fingerprint).
    pub fn save_lan_endpoint(&self, endpoint: &LanEndpoint) -> Result<(), StorageError> {
        endpoint
            .validate()
            .map_err(|e| StorageError::InvalidData(e.to_string()))?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO lan_endpoints
                (fingerprint_hex, label, platform, capabilities, host, port, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(fingerprint_hex) DO UPDATE SET
                label = excluded.label,
                platform = excluded.platform,
                capabilities = excluded.capabilities,
                host = excluded.host,
                port = excluded.port,
                last_seen_at = excluded.last_seen_at",
            params![
                endpoint.fingerprint_hex,
                endpoint.label,
                endpoint.platform.as_str(),
                endpoint.capabilities,
                endpoint.host,
                endpoint.port,
                now_millis(),
            ],
        )?;
        Ok(())
    }

    /// All saved endpoints, newest first. Corrupt rows are skipped with a
    /// warning so one bad row cannot hide the rest.
    pub fn list_lan_endpoints(&self) -> Result<Vec<LanEndpoint>, StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT fingerprint_hex, label, platform, capabilities, host, port
             FROM lan_endpoints ORDER BY last_seen_at DESC, label ASC",
        )?;
        let rows = stmt.query_map([], row_to_raw)?;
        let mut endpoints = Vec::new();
        for row in rows {
            match row?.into_endpoint() {
                Ok(endpoint) => endpoints.push(endpoint),
                Err(e) => tracing::warn!("skipping corrupt lan_endpoints row: {e}"),
            }
        }
        Ok(endpoints)
    }

    /// Read one saved endpoint. A corrupt row is an error, not `None`.
    pub fn get_lan_endpoint(
        &self,
        fingerprint_hex: &str,
    ) -> Result<Option<LanEndpoint>, StorageError> {
        if !is_discovery_fingerprint(fingerprint_hex) {
            return Err(StorageError::InvalidData(
                "fingerprint must be 16 lowercase hex chars".into(),
            ));
        }
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let row = conn
            .query_row(
                "SELECT fingerprint_hex, label, platform, capabilities, host, port
                 FROM lan_endpoints WHERE fingerprint_hex = ?1",
                params![fingerprint_hex],
                row_to_raw,
            )
            .optional()?;
        row.map(RawRow::into_endpoint).transpose()
    }

    /// Remove a saved endpoint. Returns whether a row existed.
    pub fn delete_lan_endpoint(&self, fingerprint_hex: &str) -> Result<bool, StorageError> {
        if !is_discovery_fingerprint(fingerprint_hex) {
            return Err(StorageError::InvalidData(
                "fingerprint must be 16 lowercase hex chars".into(),
            ));
        }
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let deleted = conn.execute(
            "DELETE FROM lan_endpoints WHERE fingerprint_hex = ?1",
            params![fingerprint_hex],
        )?;
        Ok(deleted > 0)
    }
}
