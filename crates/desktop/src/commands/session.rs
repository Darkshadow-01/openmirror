// Session management commands: start/stop USB, iOS USB, and WiFi sessions.

use std::sync::Arc;

use tauri::Emitter;
use tauri::State;

use openmirror_core::transport::adb;

use crate::render::Renderer;

use super::{write_frame_to_recorder, RecordingState, SessionState, ACTIVE_SERIALS};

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

    // Clean up touch tracking
    let mut starts = state.touch_starts.lock().await;
    starts.retain(|(s, _), _| s != &serial);

    // Close any open session in DB (fallback — reader task usually handles this)
    if let Some(session_id) = state.current_session_id.lock().await.take() {
        let db_lock = database_state.db.lock().await;
        if let Some(db) = db_lock.as_ref() {
            // ponytail: no bytes/frames count in the stop path — reader task
            // already writes the final count on normal exit
            let _ = db
                .update_session_end(session_id, 0, 0)
                .await
                .map_err(|e| tracing::warn!("[db] stop_session fallback failed: {e}"));
        }
    }

    // Kill the ADB forward to disconnect the transport
    if let Err(e) = adb::forward_remove_all(&serial).await {
        tracing::warn!("[session] forward_remove_all failed: {e}");
    }

    // Mark session as inactive
    ACTIVE_SERIALS.lock().unwrap().remove(&serial);

    tracing::info!("[session] stopped for {serial}");
    Ok(())
}

/// iOS USB session: lockdownd handshake → port-forward → encrypted video.
/// The iOS device runs a QUIC server on a forwarded port; we connect via
/// encrypted_video transport (same as Android WiFi path).
#[tauri::command]
#[specta::specta]
#[allow(dead_code)] // ponytail: not registered in lib.rs yet — iOS USB Year 2
pub async fn start_ios_usb_session(
    device_id: u32,
    state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    recording_state: State<'_, Arc<RecordingState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use std::time::Duration;
    use tokio::time::timeout;

    let serial = format!("ios-{device_id}");
    if !ACTIVE_SERIALS.lock().unwrap().insert(serial.clone()) {
        return Err("session already active".into());
    }
    macro_rules! release_guard {
        () => {
            ACTIVE_SERIALS.lock().unwrap().remove(&serial);
        };
    }

    let session_id = uuid::Uuid::new_v4().to_string();

    // Step 1: lockdownd handshake — pair, start service
    tracing::info!("[ios-usb] starting lockdownd handshake for device {device_id}");
    let handshake =
        openmirror_core::transport::lockdownd::lockdownd_handshake("com.apple.mobile.MCInstall")
            .await
            .map_err(|e| {
                release_guard!();
                format!("lockdownd handshake failed: {e}")
            })?;

    tracing::info!(
        "[ios-usb] device: {} ({}, {})",
        handshake.device.name,
        handshake.device.product_type,
        handshake.device.product_version
    );

    // Step 2: port-forward — forward a local port to the device's service port
    let local_port = 17100; // iOS video port
    let device_port = handshake.service_port;
    tracing::info!("[ios-usb] port forward: localhost:{local_port} -> device:{device_port}");

    // Start port-forwarding in background
    let mut forwarder_client = openmirror_core::transport::usbmuxd::UsbmuxdClient::new();
    forwarder_client.connect().await.map_err(|e| {
        release_guard!();
        format!("usbmuxd connect for forward: {e}")
    })?;

    // Spawn port forwarder task
    let forwarder_handle = tokio::spawn(async move {
        if let Err(e) = forwarder_client
            .port_forward(device_id, device_port, local_port)
            .await
        {
            tracing::error!("[ios-usb] port forward error: {e}");
        }
    });

    // Step 3: connect to forwarded port via encrypted video transport
    tracing::info!("[ios-usb] connecting to forwarded port {local_port}");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut attempt = 0;
    let mut reader;
    let _writer;

    loop {
        attempt += 1;
        match openmirror_core::transport::encrypted_video::connect_and_split(
            local_port,
            &session_id,
        )
        .await
        {
            Ok((r, w, sas)) => {
                reader = r;
                _writer = w;
                let _ = app.emit("session:fingerprint", &sas);
                break;
            }
            Err(e) => {
                if tokio::time::Instant::now() >= deadline {
                    release_guard!();
                    forwarder_handle.abort();
                    return Err(format!("timed out connecting to iOS video stream: {e}"));
                }
                let backoff = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                continue;
            }
        }
    }

    // Step 4: probe for first frame
    tracing::info!("[ios-usb] waiting for first frame");
    match timeout(Duration::from_secs(5), reader.read_frame()).await {
        Ok(Ok((seq, ts, width, height, _is_keyframe, data))) => {
            tracing::info!("[ios-usb] first frame: {width}x{height} seq={seq}");
            let r = renderer.inner().clone();
            r.feed_nal(&data, width, height, ts).map_err(|e| {
                release_guard!();
                format!("feed_nal: {e}")
            })?;

            // Cache resolution (iOS doesn't have adb wm size, use frame dims)
            state.set_resolution(width, height).await;

            // Spawn reader task
            let recording_state_clone: Arc<RecordingState> = recording_state.inner().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match reader.read_frame().await {
                        Ok((_seq, ts, width, height, _is_keyframe, data)) => {
                            if let Err(e) = r.feed_nal(&data, width, height, ts) {
                                tracing::error!("[ios-usb] feed_nal error: {e}");
                            }
                            write_frame_to_recorder(&data, &recording_state_clone).await;
                        }
                        Err(e) => {
                            tracing::error!("[ios-usb] read error: {e}");
                            break;
                        }
                    }
                }
                release_guard!();
                forwarder_handle.abort();
            });

            Ok(())
        }
        Ok(Err(e)) => {
            release_guard!();
            forwarder_handle.abort();
            Err(format!("first frame error: {e}"))
        }
        Err(_) => {
            release_guard!();
            forwarder_handle.abort();
            Err("timeout waiting for first frame".into())
        }
    }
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
    if !ACTIVE_SERIALS.lock().unwrap().insert(serial.clone()) {
        tracing::warn!("[diag] start_raw_session: serial {serial} already active");
        return Ok(());
    }
    macro_rules! release_guard {
        () => {
            ACTIVE_SERIALS.lock().unwrap().remove(&serial);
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
        let (mut reader, _writer, sas) =
            match openmirror_core::transport::encrypted_video::connect_and_split(port, &session_id)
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
                // Keep writer alive to prevent TCP write-half from closing
                let _keep_writer_alive = _writer;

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
                let session_id = {
                    let db_lock = database_state.db.lock().await;
                    match db_lock.as_ref() {
                        Some(db) => {
                            match db.insert_session(&serial, "usb").await {
                                Ok(id) => {
                                    tracing::info!("[db] session {id} started for {serial}");
                                    *state.current_session_id.lock().await = Some(id);
                                    id
                                }
                                Err(e) => {
                                    tracing::warn!("[db] insert_session failed: {e}");
                                    0
                                }
                            }
                        }
                        None => {
                            tracing::warn!("[db] not initialized, skipping session insert");
                            0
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
                    if session_id > 0 {
                        let db_lock = db_state_clone.db.lock().await;
                        if let Some(db) = db_lock.as_ref() {
                            if let Err(e) = db
                                .update_session_end(
                                    session_id,
                                    bytes_received as i64,
                                    frame_count as i64,
                                )
                                .await
                            {
                                tracing::warn!("[db] update_session_end failed: {e}");
                            } else {
                                tracing::info!(
                                    "[db] session {session_id} ended: {bytes_received}B, {frame_count}frames"
                                );
                            }
                        }
                    }
                    ACTIVE_SERIALS.lock().unwrap().remove(&serial_clone);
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
