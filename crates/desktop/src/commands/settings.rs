// SQLite-backed application settings and truthful backend capability flags.

use std::sync::Arc;

use openmirror_core::storage::settings::{
    validate_setting_value, SETTING_AUDIO_FORWARDING, SETTING_AUDIO_MUTED,
    SETTING_AUDIO_OUTPUT_DEVICE, SETTING_AUDIO_VOLUME, SETTING_MAX_BITRATE_KBPS,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use super::continuity::ContinuityState;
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
    pub audio_forwarding: bool,
    pub audio_muted: bool,
    pub audio_volume: u8,
    pub audio_output_device: String,
    pub max_bitrate_kbps: u32,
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
    pub native_surface: bool,
}

impl CapabilitiesPayload {
    // Phase 2d (#66) LAN discovery/pairing/handoff, Phase 2f (#68) clipboard,
    // notifications and file transfer, and Phase 3 (#70) desktop audio + ABR
    // are wired end-to-end, so their flags are truthfully on. iOS control is
    // read-only Year 1; rotate is still a no-op on device. `native_surface`
    // reports whether the wgpu surface actually initialized (not the build
    // feature), so headless/fallback runs truthfully report false.
    pub fn current() -> Self {
        Self::with_native_surface(crate::render::native_surface_active())
    }

    pub const fn with_native_surface(native_surface: bool) -> Self {
        Self {
            lan: true,
            audio: true,
            clipboard_sync: true,
            notifications: true,
            file_transfer: true,
            ios_control: false,
            rotate: false,
            native_surface,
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
        audio_forwarding: values.audio_forwarding,
        audio_muted: values.audio_muted,
        audio_volume: values.audio_volume,
        audio_output_device: values.audio_output_device,
        max_bitrate_kbps: values.max_bitrate_kbps,
    })
}

/// Keep the live audio runtime in sync with validated SQLite settings.
fn apply_audio_setting(
    continuity: &ContinuityState,
    key: &str,
    normalized_json: &str,
) -> Result<(), String> {
    let audio = continuity.audio();
    match key {
        SETTING_AUDIO_FORWARDING => {
            let value: bool = serde_json::from_str(normalized_json).map_err(|e| e.to_string())?;
            audio.set_forwarding(value);
        }
        SETTING_AUDIO_MUTED => {
            let value: bool = serde_json::from_str(normalized_json).map_err(|e| e.to_string())?;
            audio.set_muted(value);
        }
        SETTING_AUDIO_VOLUME => {
            let value: u8 = serde_json::from_str(normalized_json).map_err(|e| e.to_string())?;
            audio.set_volume(value);
        }
        SETTING_AUDIO_OUTPUT_DEVICE => {
            let value: String = serde_json::from_str(normalized_json).map_err(|e| e.to_string())?;
            audio.set_output_device(&value)?;
        }
        SETTING_MAX_BITRATE_KBPS => {
            let value: u32 = serde_json::from_str(normalized_json).map_err(|e| e.to_string())?;
            audio.set_max_bitrate_kbps(value);
        }
        _ => {}
    }
    Ok(())
}

/// Persist an allowlisted JSON-encoded setting value in SQLite `app_settings`.
#[tauri::command]
#[specta::specta]
pub async fn set_app_setting(
    key: String,
    value: String,
    db_state: State<'_, Arc<DatabaseState>>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    let normalized = validate_setting_value(&key, &value).map_err(|e| e.to_string())?;
    apply_audio_setting(&continuity, &key, &normalized)?;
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
        assert!(caps.audio);
        assert!(caps.clipboard_sync);
        assert!(caps.notifications);
        assert!(caps.file_transfer);
        assert!(!caps.ios_control);
        assert!(!caps.rotate);
        assert_eq!(caps.native_surface, crate::render::native_surface_active());
        assert!(!CapabilitiesPayload::with_native_surface(false).native_surface);
        assert!(CapabilitiesPayload::with_native_surface(true).native_surface);
    }

    #[test]
    fn apply_audio_setting_syncs_the_live_runtime_and_rejects_bad_devices() {
        use std::sync::Mutex;

        use crate::audio::{AudioOutputDevice, AudioSink};

        #[derive(Default)]
        struct MemorySink {
            device: Mutex<String>,
        }

        impl AudioSink for MemorySink {
            fn play(&self, _samples: &[f32]) {}

            fn set_device(&self, device: &str) -> Result<(), String> {
                *self.device.lock().unwrap_or_else(|e| e.into_inner()) = device.to_string();
                Ok(())
            }

            fn list_devices(&self) -> Vec<AudioOutputDevice> {
                Vec::new()
            }
        }

        let sink = Arc::new(MemorySink::default());
        let continuity = ContinuityState::with_audio_sink(sink.clone());
        for (key, json) in [
            (SETTING_AUDIO_FORWARDING, "true"),
            (SETTING_AUDIO_MUTED, "true"),
            (SETTING_AUDIO_VOLUME, "42"),
            (SETTING_MAX_BITRATE_KBPS, "8000"),
            (SETTING_AUDIO_OUTPUT_DEVICE, "\"Speakers\""),
        ] {
            apply_audio_setting(&continuity, key, json).expect("apply setting");
        }
        let settings = continuity.audio().settings();
        assert!(settings.forwarding);
        assert!(settings.muted);
        assert_eq!(settings.volume, 42);
        assert_eq!(settings.max_bitrate_kbps, 8_000);
        assert_eq!(settings.output_device, "Speakers");
        assert_eq!(*sink.device.lock().unwrap(), "Speakers");

        let bad = apply_audio_setting(&continuity, SETTING_AUDIO_OUTPUT_DEVICE, "\"bad\\n\"");
        assert!(bad.is_err());
        assert_eq!(continuity.audio().settings().output_device, "Speakers");
    }
}
