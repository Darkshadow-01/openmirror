// Session management commands: start/stop USB, iOS USB, and WiFi sessions.

use std::sync::Arc;

use tauri::Emitter;
use tauri::State;

use openmirror_core::transport::adb;

use crate::render::Renderer;

use super::{write_frame_to_recorder, RecordingState, SessionState, ACTIVE_SERIALS, ControlSender};

/// Stop an active mirroring session.
#[tauri::command]
#[specta::specta]
pub async fn stop_session(
    serial: String,
    state: State<'_, SessionState>,
    database_state: State<'_, Arc<super::DatabaseState>>,
) -> Result<(), String> {
    // Abort reader task if running
    if let Some(handle) = state.reader_task.lock().await.take() {
        handle.abort();
        tracing::info!("[session] aborted reader task for {serial}");
    }

    // Clear encrypted control sender
    *state.control_sender.lock().await = None;

    // Reset SAS verification for next session
    *state.sas_verified.lock().await = false;

    // Clear WiFi session state
    *state.current_serial.lock().await = None;
    *state.peer_pubkey.lock().await = None;

    // Clean up touch tracking
    let mut starts = state.touch_starts.lock().await;
    starts.retain(|(s, _), _| s != &serial);

    // Close any open session in DB (fallback — reader task usually handles this)
    if let Some(session_id) = state.current_session_id.lock().await.take() {
        let db_lock = database_state.db.lock().await;
        if let Some(db) = db_lock.as_ref() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
            let _ = db.update_session_end_fallback(&session_id, now)
                .map_err(|e| tracing::warn!("[db] stop_session fallback failed: {e}"));
        }
    }

    // Kill the ADB forward to disconnect the transport
    if let Err(e) = adb::forward_remove_all(&serial).await {
        tracing::warn!("[session] forward_remove_all failed: {e}");
    }

    // Mark session as inactive
    ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner()).remove(&serial);

    tracing::info!("[session] stopped for {serial}");
    Ok(())
}

/// Encrypted video session with E2E encryption and control support.
/// Reads H.264 frames from the ADB-forwarded port via the encrypted transport.
/// Probes the connection first — the ADB TCP forward can succeed even when the
/// Android socket isn't ready (user hasn't granted permission yet). Only returns
/// `Ok` after receiving the first frame, so the frontend retry loop works correctly.
#[tauri::command]
#[specta::specta]
pub async fn start_raw_session(
    serial: String,
    port: u16,
    state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    recording_state: State<'_, Arc<RecordingState>>,
    database_state: State<'_, Arc<super::DatabaseState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use std::time::Duration;
    use tokio::time::timeout;

    tracing::info!("[diag] start_raw_session called, port={port}");
    if !ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner()).insert(serial.clone()) {
        tracing::warn!("[diag] start_raw_session: serial {serial} already active");
        return Ok(());
    }
    macro_rules! release_guard {
        () => {
            ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner()).remove(&serial);
        };
    }
    // ponytail: 120s deadline — user may need time to grant permission on phone
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let mut attempt = 0;
    let mut r: Arc<Renderer>;
    let session_id = uuid::Uuid::new_v4().to_string();
    loop {
        attempt += 1;
        tracing::info!("[diag] attempt {attempt}: trying to connect to port {port}");
        let (mut reader, writer, sas) =
            match openmirror_core::transport::encrypted_stream::connect_and_split(port, &session_id)
                .await
            {
                Ok(s) => {
                    tracing::info!(
                        "[diag] attempt {attempt}: TCP connection established with encryption"
                    );
                    s
                }
                Err(e) => {
                    tracing::warn!("[diag] attempt {attempt}: TCP connect failed: {e}");
                    if tokio::time::Instant::now() >= deadline {
                        release_guard!();
                        return Err(format!(
                            "timed out waiting for video stream (120s), last error: {e}"
                        ));
                    }
                    // ponytail: exponential backoff — 1s, 2s, 4s, capped at 4s
                    let backoff_secs = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                    continue;
                }
            };

        r = renderer.inner().clone();

        // Emit SAS fingerprint to frontend for verification
        let _ = app.emit("session:fingerprint", &sas);

        tracing::info!("[diag] attempt {attempt}: waiting for first frame (5s timeout)");
        match timeout(Duration::from_secs(5), reader.read_frame()).await {
            Ok(Ok((seq, ts, width, height, _is_keyframe, data))) => {
                tracing::info!(
                    "[diag] attempt {attempt}: first frame received, seq={} ts={}",
                    seq,
                    ts
                );
                r.feed_nal(&data, width, height, ts).map_err(|e| {
                    release_guard!();
                    format!("feed_nal: {e}")
                })?;
                // Store encrypted control writer for input handlers
                *state.control_sender.lock().await = Some(ControlSender::Usb(writer.clone()));
                // Keep writer alive to prevent TCP write-half from closing
                let _keep_writer_alive = writer;

                // Query and cache device resolution for scroll calculations
                match adb::get_device_resolution(&serial).await {
                    Ok((w, h)) => {
                        tracing::info!("[diag] device resolution: {w}x{h}");
                        state.set_resolution(w, h).await;
                    }
                    Err(e) => {
                        tracing::warn!("[diag] failed to query device resolution: {e}");
                        release_guard!();
                        return Err(format!("failed to query device resolution: {e}"));
                    }
                }

                // Wire session lifecycle: insert session into DB
                let session_id_for_db = {
                    let db_lock = database_state.db.lock().await;
                    match db_lock.as_ref() {
                        Some(db) => {
                            let session = openmirror_core::storage::sessions::MirrorSession {
                                id: session_id.clone(),
                                started_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64,
                                ended_at: None,
                                device_id: serial.clone(),
                                transport: "usb".to_string(),
                                control_mode: "adb".to_string(),
                                platform: "android".to_string(),
                                session_key_fp: sas.clone(), // using SAS fingerprint
                                encryption_algo: "chacha20-poly1305".to_string(),
                                kex_algo: "x25519".to_string(),
                                codec: Some("h264".to_string()),
                                avg_latency_ms: None,
                                p95_latency_ms: None,
                                peak_bitrate_kbps: None,
                                avg_bitrate_kbps: None,
                                bytes_received: 0,
                                bytes_sent: 0,
                                frames_received: 0,
                                frames_dropped: 0,
                                disconnect_reason: None,
                                error_message: None,
                                recording_path: None,
                            };
                            match db.insert_session(&session) {
                                Ok(_) => {
                                    tracing::info!("[db] session {} started for {}", session.id, serial);
                                    *state.current_session_id.lock().await = Some(session.id.clone());
                                    Some(session.id)
                                }
                                Err(e) => {
                                    tracing::warn!("[db] insert_session failed: {e}");
                                    None
                                }
                            }
                        }
                        None => {
                            tracing::warn!("[db] not initialized, skipping session insert");
                            None
                        }
                    }
                };

                // Reader consumed the first frame; spawn reader task with remaining data
                let recording_state_clone: Arc<RecordingState> = recording_state.inner().clone();
                let db_state_clone = database_state.inner().clone();
                let serial_clone = serial.clone();
                let reader_handle = tokio::spawn(async move {
                    let _keep_writer = _keep_writer_alive; // move into task to keep alive
                    tracing::info!("[diag] reader task started");
                    let mut frame_count: u64 = 0;
                    let mut bytes_received: u64 = 0;
                    loop {
                        match reader.read_frame().await {
                            Ok((seq, ts, width, height, _is_keyframe, data)) => {
                                frame_count += 1;
                                bytes_received += data.len() as u64;
                                if frame_count <= 5 || frame_count.is_multiple_of(60) {
                                    tracing::info!(
                                        "[diag] reader frame #{frame_count} seq={seq} size={} len={}",
                                        data.len(),
                                        width * height
                                    );
                                }
                                if let Err(e) = r.feed_nal(&data, width, height, ts) {
                                    tracing::error!("[diag] feed_nal error: {e}");
                                }
                                // Write frame to recorder if recording is active
                                write_frame_to_recorder(&data, &recording_state_clone).await;
                            }
                            Err(e) => {
                                tracing::error!("[diag] raw video read error: {e}");
                                break;
                            }
                        }
                    }
                    tracing::warn!("[diag] reader task ended after {frame_count} frames");
                    // Update session end in DB
                    if let Some(s_id) = session_id_for_db {
                        let db_lock = db_state_clone.db.lock().await;
                        if let Some(db) = db_lock.as_ref() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
                            if let Err(e) = db.update_session_end(&s_id, now, bytes_received as i64, frame_count as i64) {
                                tracing::warn!("[db] update_session_end failed: {e}");
                            } else {
                                tracing::info!(
                                    "[db] session {s_id} ended: {bytes_received}B, {frame_count}frames"
                                );
                            }
                        }
                    }
                    ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner()).remove(&serial_clone);
                });
                // Store reader task handle for cleanup on stop_session
                *state.reader_task.lock().await = Some(reader_handle);
                return Ok(());
            }
            Ok(Err(e)) => {
                tracing::warn!(
                    "[diag] attempt {attempt}: probe read failed (socket not ready?): {e}"
                );
            }
            Err(_) => {
                tracing::warn!("[diag] attempt {attempt}: probe timed out (no frame in 5s)");
            }
        }

        if tokio::time::Instant::now() >= deadline {
            tracing::error!("[diag] timed out after {attempt} attempts");
            release_guard!();
            return Err("timed out waiting for video stream (60s)".into());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Mark the current session's SAS fingerprint as verified by the user.
/// For WiFi sessions, also persists the peer as trusted (TOFU).
#[tauri::command]
#[specta::specta]
pub async fn verify_fingerprint(state: State<'_, SessionState>) -> Result<(), String> {
    *state.sas_verified.lock().await = true;

    // Persist peer as trusted (TOFU) if WiFi session
    if let (Some(serial), Some(pk)) = (
        state.current_serial.lock().await.clone(),
        *state.peer_pubkey.lock().await,
    ) {
        if let Ok(mut trusted) = openmirror_core::crypto::trusted_peers::TrustedPeers::load() {
            if let Err(e) = trusted.trust(&serial, &pk) {
                tracing::warn!("[session] failed to persist trusted peer: {e}");
            } else {
                tracing::info!("[session] peer {serial} added to trusted_peers");
            }
        }
    }

    tracing::info!("[session] SAS fingerprint verified by user");
    Ok(())
}

/// Reject the SAS fingerprint and disconnect the session.
#[tauri::command]
#[specta::specta]
pub async fn reject_fingerprint(
    serial: String,
    state: State<'_, SessionState>,
    database_state: State<'_, Arc<super::DatabaseState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    *state.sas_verified.lock().await = false;
    let _ = app.emit("session:rejected", &serial);
    tracing::warn!("[session] SAS fingerprint rejected by user for {serial}");
    stop_session(serial, state, database_state).await
}
