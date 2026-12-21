use super::Database;
use crate::error::StorageError;
use rusqlite::params;
use serde::{Deserialize, Serialize};

pub const SETTING_THEME: &str = "theme_preference";
pub const SETTING_AUTO_CONNECT_USB: &str = "auto_connect_usb";
pub const SETTING_DEFAULT_SCALE_MODE: &str = "default_scale_mode";
pub const SETTING_AUTO_CONNECT_LAN: &str = "auto_connect_lan";
pub const SETTING_USB_FALLBACK_TO_LAN: &str = "usb_fallback_to_lan";
pub const SETTING_CLIPBOARD_SYNC: &str = "clipboard_sync";
pub const SETTING_CLIPBOARD_PAUSED: &str = "clipboard_paused";
pub const SETTING_NOTIFICATION_MIRRORING: &str = "notification_mirroring";
pub const SETTING_DRAG_DROP_TRANSFER: &str = "drag_drop_transfer";

// Phase 3 (#70): audio playback settings.
pub const SETTING_AUDIO_FORWARDING: &str = "audio_forwarding";
pub const SETTING_AUDIO_MUTED: &str = "audio_muted";
pub const SETTING_AUDIO_VOLUME: &str = "audio_volume";
pub const SETTING_AUDIO_OUTPUT_DEVICE: &str = "audio_output_device";
pub const SETTING_MAX_BITRATE_KBPS: &str = "max_bitrate_kbps";

pub const AUDIO_VOLUME_MAX: u8 = 100;
pub const AUDIO_OUTPUT_DEVICE_MAX_BYTES: usize = 256;

const BOOL_SETTING_KEYS: &[&str] = &[
    SETTING_AUTO_CONNECT_USB,
    SETTING_AUTO_CONNECT_LAN,
    SETTING_USB_FALLBACK_TO_LAN,
    SETTING_CLIPBOARD_SYNC,
    SETTING_CLIPBOARD_PAUSED,
    SETTING_NOTIFICATION_MIRRORING,
    SETTING_DRAG_DROP_TRANSFER,
];

pub const ALLOWED_SETTING_KEYS: &[&str] = &[
    SETTING_THEME,
    SETTING_AUTO_CONNECT_USB,
    SETTING_DEFAULT_SCALE_MODE,
    SETTING_AUTO_CONNECT_LAN,
    SETTING_USB_FALLBACK_TO_LAN,
    SETTING_CLIPBOARD_SYNC,
    SETTING_CLIPBOARD_PAUSED,
    SETTING_NOTIFICATION_MIRRORING,
    SETTING_DRAG_DROP_TRANSFER,
    SETTING_AUDIO_FORWARDING,
    SETTING_AUDIO_MUTED,
    SETTING_AUDIO_VOLUME,
    SETTING_AUDIO_OUTPUT_DEVICE,
    SETTING_MAX_BITRATE_KBPS,
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettingsValues {
    pub theme_preference: String,
    pub auto_connect_usb: bool,
    pub default_scale_mode: String,
    pub auto_connect_lan: bool,
    pub usb_fallback_to_lan: bool,
    pub clipboard_sync: bool,
    pub clipboard_paused: bool,
    pub notification_mirroring: bool,
    pub drag_drop_transfer: bool,
    pub audio_forwarding: bool,
    pub audio_muted: bool,
    pub audio_volume: u8,
    pub audio_output_device: String,
    pub max_bitrate_kbps: u32,
}

impl Default for AppSettingsValues {
    fn default() -> Self {
        Self {
            theme_preference: "system".to_string(),
            auto_connect_usb: true,
            default_scale_mode: "fit".to_string(),
            auto_connect_lan: false,
            usb_fallback_to_lan: false,
            clipboard_sync: false,
            clipboard_paused: true,
            notification_mirroring: false,
            drag_drop_transfer: false,
            audio_forwarding: false,
            audio_muted: false,
            audio_volume: 80,
            audio_output_device: String::new(),
            max_bitrate_kbps: 16_000,
        }
    }
}

/// Validate an `audio_output_device` value (empty means system default).
pub fn valid_audio_output_device(name: &str) -> bool {
    name.len() <= AUDIO_OUTPUT_DEVICE_MAX_BYTES && !name.chars().any(char::is_control)
}

pub fn validate_setting_value(key: &str, value_json: &str) -> Result<String, StorageError> {
    match key {
        SETTING_THEME => {
            let parsed: String = serde_json::from_str(value_json)
                .map_err(|_| StorageError::InvalidData(format!("invalid JSON for {key}")))?;
            if matches!(parsed.as_str(), "system" | "light" | "dark") {
                serde_json::to_string(&parsed)
                    .map_err(|_| StorageError::InvalidData(format!("encode failed for {key}")))
            } else {
                Err(StorageError::InvalidData(format!(
                    "unsupported {key}: {parsed}"
                )))
            }
        }
        key if BOOL_SETTING_KEYS.contains(&key) => {
            let parsed: bool = serde_json::from_str(value_json)
                .map_err(|_| StorageError::InvalidData(format!("invalid JSON for {key}")))?;
            serde_json::to_string(&parsed)
                .map_err(|_| StorageError::InvalidData(format!("encode failed for {key}")))
        }
        SETTING_DEFAULT_SCALE_MODE => {
            let parsed: String = serde_json::from_str(value_json)
                .map_err(|_| StorageError::InvalidData(format!("invalid JSON for {key}")))?;
            if matches!(parsed.as_str(), "fit" | "native" | "integer") {
                serde_json::to_string(&parsed)
                    .map_err(|_| StorageError::InvalidData(format!("encode failed for {key}")))
            } else {
                Err(StorageError::InvalidData(format!(
                    "unsupported {key}: {parsed}"
                )))
            }
        }
        SETTING_AUDIO_FORWARDING | SETTING_AUDIO_MUTED => {
            let parsed: bool = serde_json::from_str(value_json)
                .map_err(|_| StorageError::InvalidData(format!("invalid JSON for {key}")))?;
            serde_json::to_string(&parsed)
                .map_err(|_| StorageError::InvalidData(format!("encode failed for {key}")))
        }
        SETTING_AUDIO_VOLUME => {
            let parsed: u8 = serde_json::from_str(value_json)
                .map_err(|_| StorageError::InvalidData(format!("invalid JSON for {key}")))?;
            if parsed > AUDIO_VOLUME_MAX {
                return Err(StorageError::InvalidData(format!(
                    "unsupported {key}: {parsed}"
                )));
            }
            serde_json::to_string(&parsed)
                .map_err(|_| StorageError::InvalidData(format!("encode failed for {key}")))
        }
        SETTING_AUDIO_OUTPUT_DEVICE => {
            let parsed: String = serde_json::from_str(value_json)
                .map_err(|_| StorageError::InvalidData(format!("invalid JSON for {key}")))?;
            if !valid_audio_output_device(&parsed) {
                return Err(StorageError::InvalidData(format!(
                    "unsupported {key}: {parsed}"
                )));
            }
            serde_json::to_string(&parsed)
                .map_err(|_| StorageError::InvalidData(format!("encode failed for {key}")))
        }
        SETTING_MAX_BITRATE_KBPS => {
            let parsed: u32 = serde_json::from_str(value_json)
                .map_err(|_| StorageError::InvalidData(format!("invalid JSON for {key}")))?;
            if !(crate::protocol::continuity::ABR_MIN_BITRATE_KBPS
                ..=crate::protocol::continuity::ABR_MAX_BITRATE_KBPS)
                .contains(&parsed)
            {
                return Err(StorageError::InvalidData(format!(
                    "unsupported {key}: {parsed}"
                )));
            }
            serde_json::to_string(&parsed)
                .map_err(|_| StorageError::InvalidData(format!("encode failed for {key}")))
        }
        _ => Err(StorageError::InvalidData(format!(
            "unknown setting key: {key}"
        ))),
    }
}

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
            .unwrap_or_default()
            .as_millis() as i64;

        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now]
        )?;
        Ok(())
    }

    pub fn get_app_settings(&self) -> Result<AppSettingsValues, StorageError> {
        let mut out = AppSettingsValues::default();

        if let Some(raw) = self.get_setting(SETTING_THEME)? {
            match serde_json::from_str::<String>(&raw) {
                Ok(v) if matches!(v.as_str(), "system" | "light" | "dark") => {
                    out.theme_preference = v;
                }
                _ => tracing::warn!(
                    key = SETTING_THEME,
                    "corrupt app_settings value; falling back to default"
                ),
            }
        }

        for (key, slot) in [
            (SETTING_AUTO_CONNECT_USB, &mut out.auto_connect_usb),
            (SETTING_AUTO_CONNECT_LAN, &mut out.auto_connect_lan),
            (SETTING_USB_FALLBACK_TO_LAN, &mut out.usb_fallback_to_lan),
            (SETTING_CLIPBOARD_SYNC, &mut out.clipboard_sync),
            (SETTING_CLIPBOARD_PAUSED, &mut out.clipboard_paused),
            (
                SETTING_NOTIFICATION_MIRRORING,
                &mut out.notification_mirroring,
            ),
            (SETTING_DRAG_DROP_TRANSFER, &mut out.drag_drop_transfer),
        ] {
            if let Some(raw) = self.get_setting(key)? {
                match serde_json::from_str::<bool>(&raw) {
                    Ok(v) => *slot = v,
                    _ => tracing::warn!(key, "corrupt app_settings value; falling back to default"),
                }
            }
        }

        if let Some(raw) = self.get_setting(SETTING_DEFAULT_SCALE_MODE)? {
            match serde_json::from_str::<String>(&raw) {
                Ok(v) if matches!(v.as_str(), "fit" | "native" | "integer") => {
                    out.default_scale_mode = v;
                }
                _ => tracing::warn!(
                    key = SETTING_DEFAULT_SCALE_MODE,
                    "corrupt app_settings value; falling back to default"
                ),
            }
        }

        if let Some(raw) = self.get_setting(SETTING_AUDIO_FORWARDING)? {
            match serde_json::from_str::<bool>(&raw) {
                Ok(v) => out.audio_forwarding = v,
                _ => tracing::warn!(
                    key = SETTING_AUDIO_FORWARDING,
                    "corrupt app_settings value; falling back to default"
                ),
            }
        }

        if let Some(raw) = self.get_setting(SETTING_AUDIO_MUTED)? {
            match serde_json::from_str::<bool>(&raw) {
                Ok(v) => out.audio_muted = v,
                _ => tracing::warn!(
                    key = SETTING_AUDIO_MUTED,
                    "corrupt app_settings value; falling back to default"
                ),
            }
        }

        if let Some(raw) = self.get_setting(SETTING_AUDIO_VOLUME)? {
            match serde_json::from_str::<u8>(&raw) {
                Ok(v) if v <= AUDIO_VOLUME_MAX => out.audio_volume = v,
                _ => tracing::warn!(
                    key = SETTING_AUDIO_VOLUME,
                    "corrupt app_settings value; falling back to default"
                ),
            }
        }

        if let Some(raw) = self.get_setting(SETTING_AUDIO_OUTPUT_DEVICE)? {
            match serde_json::from_str::<String>(&raw) {
                Ok(v) if valid_audio_output_device(&v) => out.audio_output_device = v,
                _ => tracing::warn!(
                    key = SETTING_AUDIO_OUTPUT_DEVICE,
                    "corrupt app_settings value; falling back to default"
                ),
            }
        }

        if let Some(raw) = self.get_setting(SETTING_MAX_BITRATE_KBPS)? {
            match serde_json::from_str::<u32>(&raw) {
                Ok(v)
                    if (crate::protocol::continuity::ABR_MIN_BITRATE_KBPS
                        ..=crate::protocol::continuity::ABR_MAX_BITRATE_KBPS)
                        .contains(&v) =>
                {
                    out.max_bitrate_kbps = v;
                }
                _ => tracing::warn!(
                    key = SETTING_MAX_BITRATE_KBPS,
                    "corrupt app_settings value; falling back to default"
                ),
            }
        }

        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("settings.db")).unwrap();
        (dir, db)
    }

    #[test]
    fn audio_setting_values_are_strictly_validated() {
        for raw in ["true", "false"] {
            assert!(validate_setting_value(SETTING_AUDIO_FORWARDING, raw).is_ok());
            assert!(validate_setting_value(SETTING_AUDIO_MUTED, raw).is_ok());
        }
        assert!(validate_setting_value(SETTING_AUDIO_MUTED, "1").is_err());
        assert!(validate_setting_value(SETTING_AUDIO_MUTED, r#""true""#).is_err());

        assert!(validate_setting_value(SETTING_AUDIO_VOLUME, "0").is_ok());
        assert!(validate_setting_value(SETTING_AUDIO_VOLUME, "100").is_ok());
        assert!(validate_setting_value(SETTING_AUDIO_VOLUME, "101").is_err());
        assert!(validate_setting_value(SETTING_AUDIO_VOLUME, "-1").is_err());
        assert!(validate_setting_value(SETTING_AUDIO_VOLUME, "50.5").is_err());
        assert!(validate_setting_value(SETTING_AUDIO_VOLUME, r#""50""#).is_err());

        assert!(validate_setting_value(SETTING_AUDIO_OUTPUT_DEVICE, r#""""#).is_ok());
        assert!(validate_setting_value(SETTING_AUDIO_OUTPUT_DEVICE, r#""HDMI 0""#).is_ok());
        assert!(validate_setting_value(SETTING_AUDIO_OUTPUT_DEVICE, "123").is_err());
        assert!(validate_setting_value(SETTING_AUDIO_OUTPUT_DEVICE, r#""bad\nname""#).is_err());
        let too_long = format!("\"{}\"", "a".repeat(AUDIO_OUTPUT_DEVICE_MAX_BYTES + 1));
        assert!(validate_setting_value(SETTING_AUDIO_OUTPUT_DEVICE, &too_long).is_err());

        assert!(validate_setting_value(SETTING_MAX_BITRATE_KBPS, "1000").is_ok());
        assert!(validate_setting_value(SETTING_MAX_BITRATE_KBPS, "25000").is_ok());
        assert!(validate_setting_value(SETTING_MAX_BITRATE_KBPS, "999").is_err());
        assert!(validate_setting_value(SETTING_MAX_BITRATE_KBPS, "25001").is_err());
        assert!(validate_setting_value(SETTING_MAX_BITRATE_KBPS, r#""16000""#).is_err());
        assert!(validate_setting_value("not_a_setting", "true").is_err());
    }

    #[test]
    fn audio_settings_round_trip_through_sqlite() {
        let (_dir, db) = db();
        assert_eq!(db.get_app_settings().unwrap(), AppSettingsValues::default());

        let updates = [
            (SETTING_AUDIO_FORWARDING, "true"),
            (SETTING_AUDIO_MUTED, "true"),
            (SETTING_AUDIO_VOLUME, "35"),
            (SETTING_AUDIO_OUTPUT_DEVICE, r#""HDMI Monitor""#),
            (SETTING_MAX_BITRATE_KBPS, "25000"),
        ];
        for (key, value) in updates {
            let normalized = validate_setting_value(key, value).unwrap();
            db.set_setting(key, &normalized).unwrap();
        }
        let got = db.get_app_settings().unwrap();
        assert!(got.audio_forwarding);
        assert!(got.audio_muted);
        assert_eq!(got.audio_volume, 35);
        assert_eq!(got.audio_output_device, "HDMI Monitor");
        assert_eq!(got.max_bitrate_kbps, 25_000);
        // Existing settings stay intact.
        assert_eq!(got.theme_preference, "system");
        assert!(got.auto_connect_usb);
    }

    #[test]
    fn corrupt_audio_settings_fail_safe_to_defaults() {
        let (_dir, db) = db();
        // Bypass validation like a hand-edited/corrupt database.
        db.set_setting(SETTING_AUDIO_FORWARDING, "1").unwrap();
        db.set_setting(SETTING_AUDIO_MUTED, r#""yes""#).unwrap();
        db.set_setting(SETTING_AUDIO_VOLUME, "900").unwrap();
        db.set_setting(SETTING_AUDIO_OUTPUT_DEVICE, r#""bad\u0000device""#)
            .unwrap();
        db.set_setting(SETTING_MAX_BITRATE_KBPS, "999999").unwrap();
        let got = db.get_app_settings().unwrap();
        let defaults = AppSettingsValues::default();
        assert_eq!(got.audio_forwarding, defaults.audio_forwarding);
        assert_eq!(got.audio_muted, defaults.audio_muted);
        assert_eq!(got.audio_volume, defaults.audio_volume);
        assert_eq!(got.audio_output_device, defaults.audio_output_device);
        assert_eq!(got.max_bitrate_kbps, defaults.max_bitrate_kbps);
    }
}
