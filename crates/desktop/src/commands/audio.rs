// Phase 3 (#70): desktop audio device enumeration command.

use std::sync::Arc;

use tauri::State;

use crate::audio::AudioOutputDevice;

use super::continuity::ContinuityState;

/// List available desktop audio output devices (default marked).
#[tauri::command]
#[specta::specta]
pub async fn list_audio_output_devices(
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<Vec<AudioOutputDevice>, String> {
    let audio = continuity.audio().clone();
    tokio::task::spawn_blocking(move || audio.list_devices())
        .await
        .map_err(|e| e.to_string())
}
