use super::Database;
use crate::error::StorageError;
use rusqlite::params;
use serde::{Deserialize, Serialize};

pub const SETTING_THEME: &str = "theme_preference";
pub const SETTING_AUTO_CONNECT_USB: &str = "auto_connect_usb";
pub const SETTING_DEFAULT_SCALE_MODE: &str = "default_scale_mode";

pub const ALLOWED_SETTING_KEYS: &[&str] = &[
    SETTING_THEME,
    SETTING_AUTO_CONNECT_USB,
    SETTING_DEFAULT_SCALE_MODE,
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettingsValues {
    pub theme_preference: String,
    pub auto_connect_usb: bool,
    pub default_scale_mode: String,
}

impl Default for AppSettingsValues {
    fn default() -> Self {
        Self {
            theme_preference: "system".to_string(),
            auto_connect_usb: true,
            default_scale_mode: "fit".to_string(),
        }
    }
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
        SETTING_AUTO_CONNECT_USB => {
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

        if let Some(raw) = self.get_setting(SETTING_AUTO_CONNECT_USB)? {
            match serde_json::from_str::<bool>(&raw) {
                Ok(v) => out.auto_connect_usb = v,
                _ => tracing::warn!(
                    key = SETTING_AUTO_CONNECT_USB,
                    "corrupt app_settings value; falling back to default"
                ),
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

        Ok(out)
    }
}
