// Session management commands: USB encrypted mirroring sessions.

use std::sync::Arc;

use tauri::State;
use tauri::{Emitter, Manager};

use openmirror_core::transport::adb;

use crate::render::Renderer;

use super::continuity::{reconnect_saved_lan, ContinuityState, EVENT_TRANSPORT_HANDOFF};
use super::{ControlSender, DatabaseState, SessionState, ACTIVE_SERIALS};

async fn emit_usb_promotion_failed(
    app: &tauri::AppHandle,
    continuity: &ContinuityState,
    serial: &str,
) {
    let mut failed_promotion = false;
    for payload in continuity.usb_promotion_failed(serial) {
        failed_promotion = true;
        let _ = app.emit(EVENT_TRANSPORT_HANDOFF, payload);
    }
    // Promotion failed while the LAN leg had already dropped too: surface the
    // idle state and session end instead of claiming a dead LAN fallback.
    if failed_promotion && !continuity.has_live_lan().await {
        for payload in continuity.lan_lost(serial) {
            let _ = app.emit(EVENT_TRANSPORT_HANDOFF, payload);
        }
        let _ = app.emit("session:ended", serial);
    }
}

/// Stop an active mirroring session.
#[tauri::command]
#[specta::specta]
pub async fn stop_session(
    serial: String,
    state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    continuity: State<'_, Arc<ContinuityState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    if let Some(handle) = state.reader_task.lock().await.take() {
        handle.abort();
        let _ = handle.await;
        tracing::info!("[session] aborted reader task for {serial}");
    }
    renderer.clear_frame();

    if let Some(mut child) = state.injector_child.lock().await.take() {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }

    *state.control_sender.lock().await = None;
    *state.sas_verified.lock().await = false;

    let mut starts = state.touch_starts.lock().await;
    starts.retain(|(s, _), _| s != &serial);

    match tokio::time::timeout(
        std::time::Duration::from_secs(5),
        adb::forward_remove_all(&serial),
    )
    .await
    {
        Ok(Err(e)) => tracing::warn!("[session] forward_remove_all failed: {e}"),
        Err(_) => tracing::warn!("[session] forward_remove_all timed out (5s)"),
        Ok(Ok(())) => {}
    }

    ACTIVE_SERIALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&serial);

    continuity.stop_lan().await;
    for payload in continuity.usb_lost(&serial, false) {
        let _ = app.emit(EVENT_TRANSPORT_HANDOFF, payload);
    }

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
    continuity: State<'_, Arc<ContinuityState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use std::time::Duration;
    use tokio::time::timeout;

    tracing::info!("[diag] start_raw_session called, port={port}");
    if !ACTIVE_SERIALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(serial.clone())
    {
        tracing::debug!("[diag] start_raw_session: serial {serial} already active");
        return Ok(());
    }
    let continuity_arc = continuity.inner().clone();
    for payload in continuity_arc.usb_promoting(&serial) {
        let _ = app.emit(EVENT_TRANSPORT_HANDOFF, payload);
    }
    renderer.clear_frame();
    macro_rules! release_guard {
        () => {
            ACTIVE_SERIALS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&serial);
        };
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let mut attempt = 0;
    let mut r: Arc<Renderer>;
    let session_id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .to_string();
    loop {
        attempt += 1;
        tracing::info!("[diag] attempt {attempt}: trying to connect to port {port}");
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let conn = timeout(
            remaining.max(Duration::from_secs(1)),
            openmirror_core::transport::encrypted_stream::connect_and_split(port, &session_id),
        )
        .await
        .map_err(|_| "connect attempt timed out (budget exhausted)".to_string())
        .and_then(|res| res.map_err(|e| e.to_string()));
        let (mut reader, writer, sas) = match conn {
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
                    emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
                    return Err(format!(
                        "timed out waiting for video stream (120s), last error: {e}"
                    ));
                }
                let backoff_secs = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                continue;
            }
        };

        r = renderer.inner().clone();

        let _ = app.emit("session:fingerprint", &sas);

        tracing::info!("[diag] attempt {attempt}: waiting for first frame (5s timeout)");
        match timeout(Duration::from_secs(5), reader.read_frame()).await {
            Ok(Ok((seq, ts, width, height, _is_keyframe, data))) => {
                tracing::info!(
                    "[diag] attempt {attempt}: first frame received, seq={} ts={}",
                    seq,
                    ts
                );
                if let Err(e) = r.feed_nal(&data, width, height, ts) {
                    tracing::warn!("[diag] first-frame feed_nal failed: {e}");
                    release_guard!();
                    emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
                    return Err(format!("feed_nal: {e}"));
                }
                *state.control_sender.lock().await = Some(ControlSender::Usb(writer.clone()));
                let _keep_writer_alive = writer;

                let resolution =
                    match timeout(Duration::from_secs(10), adb::get_device_resolution(&serial))
                        .await
                    {
                        Ok(r) => r,
                        Err(_) => Err(adb::AdbError::Protocol(
                            "device resolution probe timed out (10s)".into(),
                        )),
                    };
                match resolution {
                    Ok((w, h)) => {
                        tracing::info!("[diag] device resolution: {w}x{h}");
                        state.set_resolution(w, h).await;
                    }
                    Err(e) => {
                        tracing::warn!("[diag] failed to query device resolution: {e}");
                        *state.control_sender.lock().await = None;
                        release_guard!();
                        emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
                        return Err(format!("failed to query device resolution: {e}"));
                    }
                }

                let serial_clone = serial.clone();
                let app_handle = app.clone();
                let continuity_task = continuity_arc.clone();
                let reader_handle = tokio::spawn(async move {
                    let _keep_writer = _keep_writer_alive;
                    tracing::info!("[diag] reader task started");
                    let mut frame_count: u64 = 0;
                    loop {
                        match reader.read_frame().await {
                            Ok((seq, ts, width, height, _is_keyframe, data)) => {
                                frame_count += 1;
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
                            }
                            Err(e) => {
                                tracing::error!("[diag] raw video read error: {e}");
                                break;
                            }
                        }
                    }
                    tracing::warn!("[diag] reader task ended after {frame_count} frames");
                    ACTIVE_SERIALS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&serial_clone);
                    let session_state = app_handle.state::<SessionState>();
                    *session_state.control_sender.lock().await = None;
                    let mut lan_live = continuity_task.has_live_lan().await;
                    if !lan_live {
                        let db_state = app_handle.state::<Arc<DatabaseState>>().inner().clone();
                        match reconnect_saved_lan(&continuity_task, &db_state, &app_handle).await {
                            Ok(fingerprint) => {
                                tracing::info!(
                                    "[session] USB lost for {serial_clone}; reconnected saved LAN endpoint {fingerprint}"
                                );
                                lan_live = true;
                            }
                            Err(error) => {
                                tracing::info!(
                                    "[session] USB lost for {serial_clone}; no LAN fallback: {error}"
                                );
                            }
                        }
                    }
                    for payload in continuity_task.usb_lost(&serial_clone, lan_live) {
                        let _ = app_handle.emit(EVENT_TRANSPORT_HANDOFF, payload);
                    }
                    if lan_live {
                        tracing::info!(
                            "[session] USB lost for {serial_clone}; continuing on live LAN leg"
                        );
                    } else {
                        let _ = app_handle.emit("session:ended", &serial_clone);
                    }
                });
                *state.reader_task.lock().await = Some(reader_handle);
                for payload in continuity_arc.usb_connected(&serial) {
                    let _ = app.emit(EVENT_TRANSPORT_HANDOFF, payload);
                }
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
            emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
            return Err("timed out waiting for video stream (120s)".into());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Mark the current session's SAS fingerprint as verified by the user.
#[tauri::command]
#[specta::specta]
pub async fn verify_fingerprint(
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    // Also confirms the SAS of a pending first LAN pairing and pins its key.
    continuity.inner().confirm_sas().await?;
    *state.sas_verified.lock().await = true;
    tracing::info!("[session] SAS fingerprint verified by user");
    Ok(())
}

/// Reject the SAS fingerprint and disconnect the session.
#[tauri::command]
#[specta::specta]
pub async fn reject_fingerprint(
    serial: String,
    state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    continuity: State<'_, Arc<ContinuityState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    *state.sas_verified.lock().await = false;
    let _ = app.emit("session:rejected", &serial);
    tracing::warn!("[session] SAS fingerprint rejected by user for {serial}");
    stop_session(serial, state, renderer, continuity, app).await
}
