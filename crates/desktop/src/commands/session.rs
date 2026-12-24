// Session management commands: USB encrypted mirroring sessions.

use std::sync::Arc;
use std::time::Duration;

use tauri::Emitter;
use tauri::State;

use openmirror_core::protocol::continuity::{
    CapabilityNegotiation, CAPABILITY_AUDIO, CAPABILITY_VIDEO,
};
use openmirror_core::transport::adb;
use openmirror_core::transport::encrypted_stream::{ControlWriter, UsbIncoming};

use crate::audio::{AudioRuntime, AudioSession};
use crate::render::Renderer;

use super::continuity::{ContinuityState, EVENT_TRANSPORT_HANDOFF};
use super::{ControlSender, DatabaseState, SessionState, ACTIVE_SERIALS};

/// 20 ms Opus playback cadence, same as the LAN session.
const USB_PLAYBACK_TICK: Duration = Duration::from_millis(20);

/// Honest per-session audio availability from the device's capability report
/// (ticket #87). `audio=false` means "this Android version/device cannot
/// capture playback", so the UI disables audio instead of showing silence.
#[derive(Clone, serde::Serialize)]
struct SessionCapabilitiesPayload {
    serial: String,
    audio: bool,
}

fn emit_session_capabilities(
    app: &tauri::AppHandle,
    serial: &str,
    caps: &CapabilityNegotiation,
    audio_allowed: bool,
) {
    let payload = SessionCapabilitiesPayload {
        serial: serial.to_string(),
        audio: audio_allowed && caps.capabilities & CAPABILITY_AUDIO != 0,
    };
    let _ = app.emit("session:capabilities", payload);
}

/// Send one audio-derived ABR sample over the USB control envelope. USB has no
/// heartbeat, so RTT is reported as 0 (healthy); decode/queue still drive the
/// target and the device clamps it to its 1–25 Mbps ceiling.
async fn send_usb_audio_feedback(
    writer: &ControlWriter,
    audio: &mut AudioSession,
    runtime: &AudioRuntime,
) {
    let feedback = audio.feedback(runtime, 0);
    if let Err(error) = writer.send_abr_feedback(&feedback).await {
        tracing::debug!(%error, "[audio] USB ABR feedback send failed");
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
    db_state: State<'_, Arc<DatabaseState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    {
        let guard = db_state.db.lock().await;
        if let Some(db) = guard.as_ref() {
            if let Err(e) = db.close_all_open_sessions("user_stop") {
                tracing::warn!("[db] failed to close session history: {e}");
            }
        }
    }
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
    db_state: State<'_, Arc<DatabaseState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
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
        // Audio and the capability report may precede the first video frame;
        // keep them, but only a real video frame completes the probe.
        let probe = timeout(Duration::from_secs(5), async {
            loop {
                match reader.read_incoming().await? {
                    UsbIncoming::Video(video) => {
                        if !continuity.usb_allows(CAPABILITY_VIDEO) {
                            tracing::debug!("[session] USB video dropped: screen disabled");
                            continue;
                        }
                        return Ok::<_, openmirror_core::error::TransportError>(video)
                    }
                    UsbIncoming::Capabilities(caps) => {
                        emit_session_capabilities(
                            &app,
                            &serial,
                            &caps,
                            continuity.usb_allows(CAPABILITY_AUDIO),
                        );
                    }
                    UsbIncoming::Audio(_) => {
                        tracing::debug!("[audio] USB audio arrived before the first video frame");
                    }
                }
            }
        })
        .await;
        match probe {
            Ok(Ok((seq, ts, width, height, _is_keyframe, data))) => {
                tracing::info!(
                    "[diag] attempt {attempt}: first frame received, seq={} ts={}",
                    seq,
                    ts
                );
                r.feed_nal(&data, width, height, ts).map_err(|e| {
                    tracing::warn!("[diag] first-frame feed_nal failed: {e}");
                    release_guard!();
                    format!("feed_nal: {e}")
                })?;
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
                        return Err(format!("failed to query device resolution: {e}"));
                    }
                }

                let serial_clone = serial.clone();
                let caps_serial = serial.clone();
                let app_handle = app.clone();
                let app_caps = app.clone();
                let continuity_audio = continuity.inner().clone();
                let reader_permissions = continuity.inner().clone();
                let reader_handle = tokio::spawn(async move {
                    let writer = _keep_writer_alive;
                    let runtime = continuity_audio.audio();
                    let mut audio = AudioSession::new();
                    let mut playback = tokio::time::interval(USB_PLAYBACK_TICK);
                    playback.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    tracing::info!("[diag] reader task started");
                    let mut frame_count: u64 = 0;
                    loop {
                        let incoming = tokio::select! {
                            incoming = reader.read_incoming() => Some(incoming),
                            _ = playback.tick() => None,
                        };
                        match incoming {
                            Some(Ok(UsbIncoming::Video((
                                seq,
                                ts,
                                width,
                                height,
                                _is_keyframe,
                                data,
                            )))) => {
                                if !reader_permissions.usb_allows(CAPABILITY_VIDEO) {
                                    continue;
                                }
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
                            Some(Ok(UsbIncoming::Audio(payload))) => {
                                if !reader_permissions.usb_allows(CAPABILITY_AUDIO) {
                                    continue;
                                }
                                if audio.accept_frame(&payload, runtime) && audio.wants_feedback() {
                                    send_usb_audio_feedback(&writer, &mut audio, runtime).await;
                                }
                            }
                            Some(Ok(UsbIncoming::Capabilities(caps))) => {
                                emit_session_capabilities(
                                    &app_caps,
                                    &caps_serial,
                                    &caps,
                                    reader_permissions.usb_allows(CAPABILITY_AUDIO),
                                );
                            }
                            Some(Err(e)) => {
                                tracing::error!("[diag] raw video read error: {e}");
                                break;
                            }
                            None => {
                                if audio.play_tick(runtime) && audio.wants_feedback() {
                                    send_usb_audio_feedback(&writer, &mut audio, runtime).await;
                                }
                            }
                        }
                    }
                    tracing::warn!("[diag] reader task ended after {frame_count} frames");
                    let _ = app_handle.emit("session:ended", &serial_clone);
                    ACTIVE_SERIALS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&serial_clone);
                });
                *state.reader_task.lock().await = Some(reader_handle);
                {
                    let guard = db_state.db.lock().await;
                    if let Some(db) = guard.as_ref() {
                        if let Err(e) = db.record_session_start(&serial, "usb") {
                            tracing::warn!("[db] failed to record session history: {e}");
                        }
                    }
                }
                for payload in continuity.usb_connected(&serial) {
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
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<(), String> {
    // Also confirms the SAS of a pending first LAN pairing and pins its key.
    if let Some(endpoint) = continuity.inner().confirm_sas().await? {
        let guard = db_state.db.lock().await;
        if let Some(db) = guard.as_ref() {
            if let Err(e) = db.upsert_paired_device(
                &endpoint.fingerprint_hex,
                &endpoint.label,
                endpoint.platform.as_str(),
            ) {
                tracing::warn!("[db] failed to register paired device: {e}");
            }
        }
    }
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
    db_state: State<'_, Arc<DatabaseState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    *state.sas_verified.lock().await = false;
    let _ = app.emit("session:rejected", &serial);
    tracing::warn!("[session] SAS fingerprint rejected by user for {serial}");
    stop_session(serial, state, renderer, continuity, db_state, app).await
}
