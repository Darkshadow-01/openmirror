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
    // Phase 2d (#66): LAN discovery, pairing (`pair_lan_device`), the QUIC
    // client runtime and the `transport:handoff` event are wired end-to-end,
    // so `lan` is truthfully on. Clipboard/notification/audio/file-transfer
    // *UI* flows stay off until #68 lands (their commands exist, but the
    // flags gate the listeners and controls). iOS control is read-only Year 1;
    // rotate is still a no-op on device.
    pub const fn current() -> Self {
        Self {
            lan: true,
            audio: false,
            clipboard_sync: false,
            notifications: false,
            file_transfer: false,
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
    fn only_lan_is_enabled_until_continuity_ui_lands() {
        let caps = get_capabilities();
        assert!(caps.lan);
        assert!(!caps.audio);
        assert!(!caps.clipboard_sync);
        assert!(!caps.notifications);
        assert!(!caps.file_transfer);
        assert!(!caps.ios_control);
        assert!(!caps.rotate);
    }
}
