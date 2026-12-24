// SQLite-backed application settings and truthful backend capability flags.

use std::sync::Arc;

use openmirror_core::storage::settings::{apply_setting_value, AppSettingsValues};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use super::continuity::ContinuityState;
use super::DatabaseState;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CapabilitiesPayload {
    pub lan: bool,
    pub audio: bool,
    pub video: bool,
    pub clipboard_sync: bool,
    pub notifications: bool,
    pub file_transfer: bool,
    pub control: bool,
    pub ios_control: bool,
    pub rotate: bool,
}

impl CapabilitiesPayload {
    // Phase 2d (#66) LAN discovery/pairing/handoff, Phase 2f (#68) clipboard,
    // notifications and file transfer, Phase 3 (#70) desktop audio + ABR, and
    // LAN input control (#83), and Phase 2 desktop LAN video receive/render
    // (#81, ffmpeg builds only) are wired end-to-end, so their flags are
    // truthfully on. iOS control is read-only Year 1; rotate is still a no-op
    // on device.
    pub const fn current() -> Self {
        Self {
            lan: true,
            audio: true,
            video: cfg!(feature = "ffmpeg"),
            clipboard_sync: true,
            notifications: true,
            file_transfer: true,
            control: true,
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

/// Shared command body: read validated settings from SQLite `app_settings`.
/// Corrupt or missing values fail safe to defaults with a warning log.
pub async fn read_app_settings(db_state: &DatabaseState) -> Result<AppSettingsValues, String> {
    let guard = db_state.db.lock().await;
    let db = guard
        .as_ref()
        .ok_or_else(|| "settings database is not initialized".to_string())?;
    db.get_app_settings().map_err(|e| e.to_string())
}

/// Shared command body: validate + persist an allowlisted JSON setting and
/// apply the resulting values to the live audio runtime.
pub async fn write_app_setting(
    db_state: &DatabaseState,
    continuity: &ContinuityState,
    key: &str,
    value: &str,
) -> Result<(), String> {
    // Hold the settings lock across apply+persist so concurrent writes cannot
    // leave the live audio runtime on a stale snapshot.
    let guard = db_state.db.lock().await;
    let db = guard
        .as_ref()
        .ok_or_else(|| "settings database is not initialized".to_string())?;
    let mut values = db.get_app_settings().map_err(|e| e.to_string())?;
    let normalized = apply_setting_value(&mut values, key, value).map_err(|e| e.to_string())?;
    continuity.audio().apply_settings(&values)?;
    db.set_setting(key, &normalized).map_err(|e| e.to_string())
}

/// Read validated application settings from SQLite `app_settings`.
#[tauri::command]
#[specta::specta]
pub async fn get_app_settings(
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<AppSettingsValues, String> {
    read_app_settings(db_state.inner()).await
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
    write_app_setting(db_state.inner(), continuity.inner(), &key, &value).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_match_wired_continuity_backends() {
        let caps = get_capabilities();
        assert!(caps.lan);
        assert!(caps.audio);
        assert_eq!(caps.video, cfg!(feature = "ffmpeg"));
        assert!(caps.clipboard_sync);
        assert!(caps.notifications);
        assert!(caps.file_transfer);
        assert!(caps.control);
        assert!(!caps.ios_control);
        assert!(!caps.rotate);
    }

    #[tokio::test]
    async fn write_app_setting_persists_and_syncs_live_audio_runtime() {
        use std::sync::Mutex;

        use openmirror_core::storage::settings::{
            SETTING_AUDIO_FORWARDING, SETTING_AUDIO_MUTED, SETTING_AUDIO_OUTPUT_DEVICE,
            SETTING_AUDIO_VOLUME, SETTING_MAX_BITRATE_KBPS,
        };
        use openmirror_core::storage::Database;

        use crate::audio::{AudioOutputDevice, AudioSink};

        #[derive(Default)]
        struct MemorySink {
            device: Mutex<String>,
            fail: Mutex<Option<String>>,
        }

        impl AudioSink for MemorySink {
            fn play(&self, _samples: &[f32]) {}

            fn set_device(&self, device: &str) -> Result<(), String> {
                if let Some(error) = self.fail.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    return Err(error);
                }
                *self.device.lock().unwrap_or_else(|e| e.into_inner()) = device.to_string();
                Ok(())
            }

            fn list_devices(&self) -> Vec<AudioOutputDevice> {
                Vec::new()
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(dir.path().join("settings.db")).unwrap();
        let db_state = DatabaseState::new();
        *db_state.db.lock().await = Some(db);
        let sink = Arc::new(MemorySink::default());
        let continuity = ContinuityState::with_audio_sink(sink.clone());

        for (key, json) in [
            (SETTING_AUDIO_FORWARDING, "true"),
            (SETTING_AUDIO_MUTED, "true"),
            (SETTING_AUDIO_VOLUME, "42"),
            (SETTING_MAX_BITRATE_KBPS, "8000"),
            (SETTING_AUDIO_OUTPUT_DEVICE, "\"Speakers\""),
        ] {
            write_app_setting(&db_state, &continuity, key, json)
                .await
                .expect("apply setting");
        }
        let settings = continuity.audio().settings();
        assert!(settings.forwarding);
        assert!(settings.muted);
        assert_eq!(settings.volume, 42);
        assert_eq!(settings.max_bitrate_kbps, 8_000);
        assert_eq!(settings.output_device, "Speakers");
        assert_eq!(*sink.device.lock().unwrap(), "Speakers");

        let bad = write_app_setting(
            &db_state,
            &continuity,
            SETTING_AUDIO_OUTPUT_DEVICE,
            "\"bad\\n\"",
        )
        .await;
        assert!(bad.is_err());
        assert_eq!(continuity.audio().settings().output_device, "Speakers");

        write_app_setting(&db_state, &continuity, "clipboard_sync", "true")
            .await
            .unwrap();
        let stored = read_app_settings(&db_state).await.unwrap();
        assert!(stored.clipboard_sync);
        assert_eq!(stored.audio_volume, 42);

        *sink.fail.lock().unwrap() = Some("missing device".into());
        let failed = write_app_setting(
            &db_state,
            &continuity,
            SETTING_AUDIO_OUTPUT_DEVICE,
            "\"Missing\"",
        )
        .await;
        assert!(failed.is_err());
        let stored = read_app_settings(&db_state).await.unwrap();
        assert_eq!(stored.audio_output_device, "Speakers");
    }
}
