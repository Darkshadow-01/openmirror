use super::Database;
use crate::error::StorageError;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone)]
pub struct Device {
    pub id: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub serial: String,
    pub platform: String,
    pub display_name: Option<String>,
    pub model: Option<String>,
    pub manufacturer: Option<String>,
    pub os_version: Option<String>,
    pub last_seen_at: Option<i64>,
    pub last_seen_transport: Option<String>,
    pub trusted: bool,
    pub pubkey_fp: Option<String>,
    pub preferred_resolution: String,
    pub preferred_bitrate_kbps: i32,
    pub preferred_codec: String,
    pub notes: Option<String>,
}

impl Database {
    pub fn get_device_by_serial(&self, serial: &str) -> Result<Option<Device>, StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());

        let mut stmt = conn.prepare(
            "SELECT id, created_at, updated_at, serial, platform, display_name, 
                    model, manufacturer, os_version, last_seen_at, last_seen_transport, 
                    trusted, pubkey_fp, preferred_resolution, preferred_bitrate_kbps, 
                    preferred_codec, notes 
             FROM devices WHERE serial = ?1",
        )?;

        let device = stmt
            .query_row(params![serial], |row| {
                Ok(Device {
                    id: row.get(0)?,
                    created_at: row.get(1)?,
                    updated_at: row.get(2)?,
                    serial: row.get(3)?,
                    platform: row.get(4)?,
                    display_name: row.get(5)?,
                    model: row.get(6)?,
                    manufacturer: row.get(7)?,
                    os_version: row.get(8)?,
                    last_seen_at: row.get(9)?,
                    last_seen_transport: row.get(10)?,
                    trusted: row.get::<_, i64>(11)? != 0,
                    pubkey_fp: row.get(12)?,
                    preferred_resolution: row.get(13)?,
                    preferred_bitrate_kbps: row.get(14)?,
                    preferred_codec: row.get(15)?,
                    notes: row.get(16)?,
                })
            })
            .optional()?;

        Ok(device)
    }

    pub fn upsert_device(&self, device: &Device) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());

        conn.execute(
            "INSERT INTO devices (
                id, created_at, updated_at, serial, platform, display_name, 
                model, manufacturer, os_version, last_seen_at, last_seen_transport, 
                trusted, pubkey_fp, preferred_resolution, preferred_bitrate_kbps, 
                preferred_codec, notes
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17
            )
            ON CONFLICT(serial) DO UPDATE SET
                updated_at = excluded.updated_at,
                platform = excluded.platform,
                display_name = coalesce(excluded.display_name, devices.display_name),
                model = coalesce(excluded.model, devices.model),
                manufacturer = coalesce(excluded.manufacturer, devices.manufacturer),
                os_version = coalesce(excluded.os_version, devices.os_version),
                last_seen_at = excluded.last_seen_at,
                last_seen_transport = excluded.last_seen_transport,
                trusted = excluded.trusted,
                pubkey_fp = coalesce(excluded.pubkey_fp, devices.pubkey_fp),
                preferred_resolution = excluded.preferred_resolution,
                preferred_bitrate_kbps = excluded.preferred_bitrate_kbps,
                preferred_codec = excluded.preferred_codec,
                notes = coalesce(excluded.notes, devices.notes)",
            params![
                device.id,
                device.created_at,
                device.updated_at,
                device.serial,
                device.platform,
                device.display_name,
                device.model,
                device.manufacturer,
                device.os_version,
                device.last_seen_at,
                device.last_seen_transport,
                if device.trusted { 1_i64 } else { 0_i64 },
                device.pubkey_fp,
                device.preferred_resolution,
                device.preferred_bitrate_kbps,
                device.preferred_codec,
                device.notes
            ],
        )?;

        Ok(())
    }
}
