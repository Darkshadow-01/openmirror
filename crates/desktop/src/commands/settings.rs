// SQLite-backed application settings and truthful backend capability flags.

use std::sync::Arc;

use openmirror_core::storage::settings::validate_setting_value;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use super::DatabaseState;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AppSettingsPayload {
    pub theme_preference: String,
    pub auto_connect_usb: bool,
    pub default_scale_mode: String,
    pub auto_connect_lan: bool,
    pub usb_fallback_to_lan: bool,
    pub clipboard_sync: bool,
    pub clipboard_paused: bool,
    pub notification_mirroring: bool,
    pub drag_drop_transfer: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CapabilitiesPayload {
    pub lan: bool,
    pub audio: bool,
    pub clipboard_sync: bool,
    pub notifications: bool,
    pub file_transfer: bool,
    pub ios_control: bool,
    pub rotate: bool,
}

impl CapabilitiesPayload {
    // Phase 2f (#68): clipboard sync, notification mirroring + quick reply,
    // and chunked SHA-256 file transfer are wired end-to-end over encrypted
    // QUIC streams, so their flags are truthfully on. Audio (Phase 3), iOS
    // control (Year 1 read-only skeleton) and rotate stay off.
    pub const fn current() -> Self {
        Self {
            lan: true,
            audio: false,
            clipboard_sync: true,
            notifications: true,
            file_transfer: true,
            ios_control: false,
            rotate: false,
        }
    }
}

/// Return truthful feature availability for the current desktop backend build.
#[tauri::command]
#[specta::specta]
pub fn get_capabilities() -> CapabilitiesPayload {
    CapabilitiesPayload::current()
}

/// Read validated application settings from SQLite `app_settings`.
/// Corrupt or missing values fail safe to defaults with a warning log.
#[tauri::command]
#[specta::specta]
pub async fn get_app_settings(
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<AppSettingsPayload, String> {
    let guard = db_state.db.lock().await;
    let db = guard
        .as_ref()
        .ok_or_else(|| "settings database is not initialized".to_string())?;
    let values = db.get_app_settings().map_err(|e| e.to_string())?;
    Ok(AppSettingsPayload {
        theme_preference: values.theme_preference,
        auto_connect_usb: values.auto_connect_usb,
        default_scale_mode: values.default_scale_mode,
        auto_connect_lan: values.auto_connect_lan,
        usb_fallback_to_lan: values.usb_fallback_to_lan,
        clipboard_sync: values.clipboard_sync,
        clipboard_paused: values.clipboard_paused,
        notification_mirroring: values.notification_mirroring,
        drag_drop_transfer: values.drag_drop_transfer,
    })
}

/// Persist an allowlisted JSON-encoded setting value in SQLite `app_settings`.
#[tauri::command]
#[specta::specta]
pub async fn set_app_setting(
    key: String,
    value: String,
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<(), String> {
    let normalized = validate_setting_value(&key, &value).map_err(|e| e.to_string())?;
    let guard = db_state.db.lock().await;
    let db = guard
        .as_ref()
        .ok_or_else(|| "settings database is not initialized".to_string())?;
    db.set_setting(&key, &normalized).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_match_wired_continuity_backends() {
        let caps = get_capabilities();
        assert!(caps.lan);
        assert!(caps.clipboard_sync);
        assert!(caps.notifications);
        assert!(caps.file_transfer);
        assert!(!caps.audio);
        assert!(!caps.ios_control);
        assert!(!caps.rotate);
    }
}
