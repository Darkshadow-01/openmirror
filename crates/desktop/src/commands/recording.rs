// Recording commands.

use std::path::PathBuf;
use std::sync::Arc;

use tauri::State;

use openmirror_core::recording::Recorder;

use super::RecordingState;

#[tauri::command]
#[specta::specta]
pub async fn start_recording(
    output_path: String,
    state: State<'_, Arc<RecordingState>>,
) -> Result<(), String> {
    let mut recorder_lock = state.recorder.lock().await;
    if recorder_lock.is_some() {
        return Err("Already recording".into());
    }

    let mut recorder = Recorder::new(PathBuf::from(&output_path));
    recorder.start().await?;
    *recorder_lock = Some(recorder);

    tracing::info!("[recording] started: {output_path}");
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn stop_recording(state: State<'_, Arc<RecordingState>>) -> Result<String, String> {
    let mut recorder_lock = state.recorder.lock().await;
    if let Some(mut recorder) = recorder_lock.take() {
        recorder.stop().await?;
        let path = recorder.output_path().to_string_lossy().to_string();
        tracing::info!("[recording] stopped: {path}");
        Ok(path)
    } else {
        Err("Not recording".into())
    }
}

/// Write a frame to the active recorder if recording is in progress.
/// This is called from the frame reader loop.
pub async fn write_frame_to_recorder(data: &[u8], state: &RecordingState) {
    let mut recorder_lock = state.recorder.lock().await;
    if let Some(recorder) = recorder_lock.as_mut() {
        if let Err(e) = recorder.write_frame(data).await {
            tracing::error!("[recorder] write error: {e}");
        }
    }
}
