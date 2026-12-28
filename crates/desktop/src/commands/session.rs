// Session management commands: USB encrypted mirroring sessions.

use std::sync::Arc;
use std::time::Duration;

use tauri::State;
use tauri::{Emitter, Manager};

use openmirror_core::protocol::continuity::{
    CapabilityNegotiation, CAPABILITY_AUDIO, CAPABILITY_VIDEO,
};
use openmirror_core::transport::adb;
use openmirror_core::transport::encrypted_stream::{ControlWriter, UsbIncoming};

use crate::audio::{AudioRuntime, AudioSession};
use crate::render::Renderer;

use super::continuity::{
    reconnect_saved_lan, video_settings_from_prefs, ContinuityState, TransportHandoffPayload,
    VideoCapabilitiesPayload, EVENT_TRANSPORT_HANDOFF, EVENT_VIDEO_CAPABILITIES,
};
use super::{ActiveTransport, ControlSender, DatabaseState, SessionState, ACTIVE_SERIALS};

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

fn emit_video_capabilities(app: &tauri::AppHandle, payload: VideoCapabilitiesPayload) {
    let _ = app.emit(EVENT_VIDEO_CAPABILITIES, payload);
}

/// Apply persisted per-device prefs over the active USB session (#101),
/// clamped into the device's advertised support. No-op until both device
/// identity and video capabilities have arrived.
pub(super) async fn apply_usb_video_prefs(
    continuity: &ContinuityState,
    db_state: &DatabaseState,
    writer: &ControlWriter,
    serial: &str,
) {
    let Some(fingerprint) = continuity.usb_video_fingerprint() else {
        return;
    };
    let Some((active_serial, caps)) = continuity.usb_video_capabilities() else {
        return;
    };
    if active_serial != serial {
        return;
    }
    let prefs = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.get_paired_device(&fingerprint).ok().flatten())
            .and_then(|device| {
                video_settings_from_prefs(
                    &device.preferred_codec,
                    device.preferred_max_size,
                    device.preferred_max_fps,
                    device.preferred_bitrate_kbps,
                )
                .ok()
            })
    };
    let Some(prefs) = prefs else {
        return;
    };
    match caps.clamp_settings(&prefs) {
        Ok(effective) => {
            if let Err(error) = writer.send_video_settings(&effective).await {
                tracing::warn!(%error, "[video] USB video settings send failed");
            }
        }
        Err(error) => tracing::warn!(%error, "[video] USB video settings negotiation failed"),
    }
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

pub(crate) struct StopOutcome {
    pub transport: ActiveTransport,
    pub handoff: Vec<TransportHandoffPayload>,
}

/// Tear down the active session only when `serial` matches its owner. Shared
/// `SessionState` fields and the LAN/USB legs are cleared under the active
/// session guard so a stale stop or a concurrent new start cannot interleave.
pub(crate) async fn stop_session_inner(
    serial: &str,
    state: &SessionState,
    renderer: Option<&Renderer>,
    continuity: &ContinuityState,
    db_state: &DatabaseState,
) -> Result<Option<StopOutcome>, String> {
    let _lifecycle = state.lifecycle.lock().await;
    stop_session_inner_unlocked(serial, state, renderer, continuity, db_state).await
}

/// Tear down `serial` when it still owns the active slot. Caller must hold
/// `SessionState::lifecycle`.
pub(crate) async fn stop_session_inner_unlocked(
    serial: &str,
    state: &SessionState,
    renderer: Option<&Renderer>,
    continuity: &ContinuityState,
    db_state: &DatabaseState,
) -> Result<Option<StopOutcome>, String> {
    let mut active = state.active_session.lock().await;
    let Some(session) = active.as_ref() else {
        return Ok(None);
    };
    if session.serial != serial {
        return Ok(None);
    }
    let transport = session.transport;
    *active = None;

    {
        let guard = db_state.db.lock().await;
        if let Some(db) = guard.as_ref() {
            if let Err(e) = db.close_open_session(serial, "user_stop") {
                tracing::warn!("[db] failed to close session history: {e}");
            }
        }
    }

    if transport == ActiveTransport::Usb {
        if let Some(handle) = state.reader_task.lock().await.take() {
            handle.abort();
            let _ = handle.await;
            tracing::info!("[session] aborted reader task for {serial}");
        }
        if let Some(mut child) = state.injector_child.lock().await.take() {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        *state.control_sender.lock().await = None;
        state.set_active_port(None).await;
        *state.resolution.lock().await = None;
        state.clear_last_error().await;
        ACTIVE_SERIALS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(serial);
        continuity.clear_usb_video_capabilities(serial);
    }
    if let Some(renderer) = renderer {
        renderer.clear_frame();
    }
    *state.sas_verified.lock().await = false;

    let mut starts = state.touch_starts.lock().await;
    starts.retain(|(s, _), _| s != serial);
    let mut multi = state.multi_touch_pointers.lock().await;
    multi.retain(|(s, _), _| s != serial);
    drop(starts);
    drop(multi);

    let _ = continuity.stop_lan_for(serial).await;
    let mut handoff = continuity.usb_lost(serial, false);
    handoff.extend(continuity.lan_lost(serial));

    Ok(Some(StopOutcome { transport, handoff }))
}

pub(crate) async fn finish_stop_session(
    serial: &str,
    outcome: StopOutcome,
    app: &tauri::AppHandle,
    rejected: bool,
) {
    if rejected {
        let _ = app.emit("session:rejected", serial);
    }
    if outcome.transport == ActiveTransport::Usb {
        match tokio::time::timeout(
            std::time::Duration::from_secs(5),
            adb::forward_remove_all(serial),
        )
        .await
        {
            Ok(Err(e)) => tracing::warn!("[session] forward_remove_all failed: {e}"),
            Err(_) => tracing::warn!("[session] forward_remove_all timed out (5s)"),
            Ok(Ok(())) => {}
        }
    }
    for payload in outcome.handoff {
        let _ = app.emit(EVENT_TRANSPORT_HANDOFF, payload);
    }
}

/// Explicitly tear down any different-serial active session before claiming
/// the shared slot for a new USB session. Serialized by `lifecycle`.
pub(crate) async fn claim_usb_session_replacing_active(
    serial: &str,
    state: &SessionState,
    renderer: Option<&Renderer>,
    continuity: &ContinuityState,
    db_state: &DatabaseState,
) -> Result<
    (
        Option<super::ActiveSession>,
        u64,
        Option<(String, StopOutcome)>,
    ),
    String,
> {
    let _lifecycle = state.lifecycle.lock().await;
    let mut replaced = None;
    if let Some(previous) = state.active_session_snapshot().await {
        if previous.serial != serial || previous.transport != ActiveTransport::Usb {
            if let Some(outcome) =
                stop_session_inner_unlocked(&previous.serial, state, renderer, continuity, db_state)
                    .await?
            {
                replaced = Some((previous.serial, outcome));
            }
        }
    }
    let (previous_session, generation) = state.begin_session(serial, ActiveTransport::Usb).await;
    Ok((previous_session, generation, replaced))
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
    let Some(outcome) = stop_session_inner(
        &serial,
        state.inner(),
        Some(renderer.inner().as_ref()),
        continuity.inner(),
        db_state.inner(),
    )
    .await?
    else {
        tracing::debug!("[session] ignored stale stop for {serial}");
        return Ok(());
    };
    finish_stop_session(&serial, outcome, &app, false).await;
    tracing::info!("[session] stopped for {serial}");
    Ok(())
}

/// Encrypted video session with E2E encryption and control support.
/// Reads H.264 frames from the ADB-forwarded port via the encrypted transport.
/// Probes the connection first — the ADB TCP forward can succeed even when the
/// Android socket isn't ready (user hasn't granted permission yet). Only returns
/// `Ok` after receiving the first frame authorized on both sides.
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
    macro_rules! release_guard {
        () => {
            ACTIVE_SERIALS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&serial);
        };
    }
    let (previous_session, generation, replaced) = match claim_usb_session_replacing_active(
        &serial,
        state.inner(),
        Some(renderer.inner().as_ref()),
        continuity.inner(),
        db_state.inner(),
    )
    .await
    {
        Ok(claimed) => claimed,
        Err(error) => {
            release_guard!();
            return Err(error);
        }
    };
    if let Some((replaced_serial, outcome)) = replaced {
        finish_stop_session(&replaced_serial, outcome, &app, false).await;
    }
    let continuity_arc = continuity.inner().clone();
    for payload in continuity_arc.usb_promoting(&serial) {
        let _ = app.emit(EVENT_TRANSPORT_HANDOFF, payload);
    }
    renderer.clear_frame();
    macro_rules! restore_session {
        () => {
            state
                .restore_session_if_current(&serial, generation, previous_session.clone())
                .await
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
        if !state
            .is_active_session_generation(&serial, ActiveTransport::Usb, generation)
            .await
        {
            release_guard!();
            return Err("session stopped".into());
        }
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
                if !state
                    .is_active_session_generation(&serial, ActiveTransport::Usb, generation)
                    .await
                {
                    release_guard!();
                    return Err("session stopped".into());
                }
                tracing::info!(
                    "[diag] attempt {attempt}: TCP connection established with encryption"
                );
                s
            }
            Err(e) => {
                tracing::warn!("[diag] attempt {attempt}: TCP connect failed: {e}");
                if tokio::time::Instant::now() >= deadline {
                    restore_session!();
                    release_guard!();
                    emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
                    state.set_last_error("timeout").await;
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
        if !state.activate_usb_session(&serial, generation).await {
            release_guard!();
            return Err("session stopped".into());
        }
        let _ = app.emit("session:fingerprint", &sas);

        tracing::info!("[diag] attempt {attempt}: waiting for authorized first frame");
        // Zero frames before consent: keep the connection open until the user
        // verifies the SAS, dropping pre-consent media while metadata still
        // flows so verification can complete.
        let probe: Result<
            openmirror_core::transport::VideoFrameData,
            openmirror_core::error::TransportError,
        > = loop {
            if !state
                .is_active_session_generation(&serial, ActiveTransport::Usb, generation)
                .await
            {
                release_guard!();
                return Err("session stopped".into());
            }
            if tokio::time::Instant::now() >= deadline {
                restore_session!();
                release_guard!();
                emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
                state.set_last_error("timeout").await;
                return Err("timed out waiting for video stream (120s)".into());
            }
            match timeout(Duration::from_millis(250), reader.read_incoming()).await {
                Err(_) => continue,
                Ok(Err(e)) => break Err(e),
                Ok(Ok(UsbIncoming::Video(video))) => {
                    if !continuity.usb_allows(CAPABILITY_VIDEO) {
                        tracing::debug!("[session] USB video dropped: screen disabled");
                        continue;
                    }
                    if !state
                        .sas_verified_for(&serial, ActiveTransport::Usb, generation)
                        .await
                    {
                        tracing::debug!("[session] USB video dropped before SAS verification");
                        continue;
                    }
                    if !video.4 {
                        tracing::debug!("[session] USB video dropped: waiting for keyframe");
                        continue;
                    }
                    break Ok(video);
                }
                Ok(Ok(UsbIncoming::Capabilities(caps))) => {
                    emit_session_capabilities(
                        &app,
                        &serial,
                        &caps,
                        continuity.usb_allows(CAPABILITY_AUDIO),
                    );
                }
                Ok(Ok(UsbIncoming::VideoCapabilities(caps))) => {
                    let payload = continuity
                        .inner()
                        .store_usb_video_capabilities(&serial, caps);
                    emit_video_capabilities(&app, payload);
                }
                Ok(Ok(UsbIncoming::DeviceIdentity(fingerprint))) => {
                    if let Some(payload) = continuity
                        .inner()
                        .store_usb_video_identity(&serial, &fingerprint)
                    {
                        emit_video_capabilities(&app, payload);
                    }
                }
                Ok(Ok(UsbIncoming::Audio(_))) => {
                    tracing::debug!("[audio] USB audio dropped before authorization");
                }
            }
        };
        match probe {
            Ok((seq, ts, width, height, _is_keyframe, data)) => {
                tracing::info!(
                    "[diag] attempt {attempt}: first frame received, seq={} ts={}",
                    seq,
                    ts
                );
                if !state
                    .is_active_session_generation(&serial, ActiveTransport::Usb, generation)
                    .await
                {
                    release_guard!();
                    return Err("session stopped".into());
                }
                if let Err(e) = r.feed_nal(&data, width, height, ts) {
                    tracing::warn!("[diag] first-frame feed_nal failed: {e}");
                    restore_session!();
                    release_guard!();
                    emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
                    state.set_last_error("protocol_error").await;
                    return Err(format!("feed_nal: {e}"));
                }
                apply_usb_video_prefs(continuity.inner(), &db_state, &writer, &serial).await;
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
                        restore_session!();
                        release_guard!();
                        emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
                        state.set_last_error("device_probe_failed").await;
                        return Err(format!("failed to query device resolution: {e}"));
                    }
                }

                let serial_clone = serial.clone();
                let caps_serial = serial.clone();
                let app_handle = app.clone();
                let app_caps = app.clone();
                let continuity_reader = continuity.inner().clone();
                let continuity_task = continuity_arc.clone();
                let reader_permissions = continuity.inner().clone();
                let db_reader = db_state.inner().clone();
                let reader_generation = generation;
                let reader_handle = tokio::spawn(async move {
                    let writer = _keep_writer_alive;
                    let runtime = continuity_reader.audio();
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
                                if !app_handle
                                    .state::<SessionState>()
                                    .sas_verified_for(
                                        &serial_clone,
                                        ActiveTransport::Usb,
                                        reader_generation,
                                    )
                                    .await
                                {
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
                                if !app_handle
                                    .state::<SessionState>()
                                    .sas_verified_for(
                                        &serial_clone,
                                        ActiveTransport::Usb,
                                        reader_generation,
                                    )
                                    .await
                                {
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
                            Some(Ok(UsbIncoming::VideoCapabilities(caps))) => {
                                let payload = continuity_reader
                                    .store_usb_video_capabilities(&caps_serial, caps);
                                emit_video_capabilities(&app_caps, payload);
                                apply_usb_video_prefs(
                                    &continuity_reader,
                                    &db_reader,
                                    &writer,
                                    &caps_serial,
                                )
                                .await;
                            }
                            Some(Ok(UsbIncoming::DeviceIdentity(fingerprint))) => {
                                if let Some(payload) = continuity_reader
                                    .store_usb_video_identity(&caps_serial, &fingerprint)
                                {
                                    emit_video_capabilities(&app_caps, payload);
                                }
                                apply_usb_video_prefs(
                                    &continuity_reader,
                                    &db_reader,
                                    &writer,
                                    &caps_serial,
                                )
                                .await;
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
                    let session_state = app_handle.state::<SessionState>();
                    if !session_state
                        .is_active_session_generation(
                            &serial_clone,
                            ActiveTransport::Usb,
                            reader_generation,
                        )
                        .await
                    {
                        tracing::info!(
                            "[session] stale USB reader ended for {serial_clone}; ignoring"
                        );
                        return;
                    }
                    ACTIVE_SERIALS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&serial_clone);
                    let lost_fingerprint = continuity_reader.usb_video_fingerprint();
                    continuity_reader.clear_usb_video_capabilities(&serial_clone);
                    *session_state.control_sender.lock().await = None;
                    let mut lan_live = continuity_task.has_live_lan().await;
                    if !lan_live {
                        let db_state = app_handle.state::<Arc<DatabaseState>>().inner().clone();
                        match reconnect_saved_lan(
                            &continuity_task,
                            &db_state,
                            session_state.inner(),
                            Some(&app_handle),
                            &serial_clone,
                            reader_generation,
                            lost_fingerprint.as_deref(),
                        )
                        .await
                        {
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
                {
                    let active = state.active_session.lock().await;
                    if !active
                        .as_ref()
                        .is_some_and(|s| s.serial == serial && s.transport == ActiveTransport::Usb)
                    {
                        drop(active);
                        if let Some(handle) = state.reader_task.lock().await.take() {
                            handle.abort();
                            let _ = handle.await;
                        }
                        release_guard!();
                        return Err("session stopped".into());
                    }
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
                    state.set_active_port(Some(port)).await;
                    state.clear_last_error().await;
                }
                return Ok(());
            }
            Err(e) => {
                tracing::warn!(
                    "[diag] attempt {attempt}: probe read failed (socket not ready?): {e}"
                );
            }
        }

        if tokio::time::Instant::now() >= deadline {
            tracing::error!("[diag] timed out after {attempt} attempts");
            restore_session!();
            release_guard!();
            emit_usb_promotion_failed(&app, &continuity_arc, &serial).await;
            state.set_last_error("timeout").await;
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
    verify_fingerprint_inner(
        state.inner(),
        continuity.inner().as_ref(),
        db_state.inner().as_ref(),
    )
    .await
}

pub(super) async fn verify_fingerprint_inner(
    state: &SessionState,
    continuity: &ContinuityState,
    db_state: &DatabaseState,
) -> Result<(), String> {
    let active = state
        .active_session_snapshot()
        .await
        .ok_or_else(|| "no active session to verify".to_string())?;
    // Also confirms the SAS of a pending first LAN pairing and pins its key.
    if let Some(confirmed) = continuity.confirm_sas_for(state, Some(&active)).await? {
        let endpoint = confirmed.endpoint;
        let owner_ok = match active.transport {
            ActiveTransport::Lan => active.serial == endpoint.fingerprint_hex,
            // A fallback LAN leg remains owned by the active USB session;
            // confirm_sas_for checked the handle's exact owner + generation.
            ActiveTransport::Usb => true,
        };
        if !owner_ok || state.active_session_snapshot().await.as_ref() != Some(&active) {
            if confirmed.pinned {
                continuity
                    .unpin_lan_fingerprint(&endpoint.fingerprint_hex)
                    .await;
            }
            continuity.stop_lan_matching(Some(confirmed.id), None).await;
            return Err("active session changed during SAS verification".into());
        }
        let saved_prefs = {
            let guard = db_state.db.lock().await;
            if let Some(db) = guard.as_ref() {
                if let Err(e) = db.upsert_paired_device(
                    &endpoint.fingerprint_hex,
                    &endpoint.label,
                    endpoint.platform.as_str(),
                ) {
                    tracing::warn!("[db] failed to register paired device: {e}");
                }
                db.get_paired_device(&endpoint.fingerprint_hex)
                    .ok()
                    .flatten()
                    .and_then(|device| {
                        video_settings_from_prefs(
                            &device.preferred_codec,
                            device.preferred_max_size,
                            device.preferred_max_fps,
                            device.preferred_bitrate_kbps,
                        )
                        .ok()
                    })
            } else {
                None
            }
        };
        if state.active_session_snapshot().await.as_ref() != Some(&active) {
            if confirmed.pinned {
                continuity
                    .unpin_lan_fingerprint(&endpoint.fingerprint_hex)
                    .await;
            }
            continuity.stop_lan_matching(Some(confirmed.id), None).await;
            return Err("active session changed during SAS verification".into());
        }
        if let Some(prefs) = saved_prefs {
            if let Err(error) = continuity
                .send_lan_video_settings(&endpoint.fingerprint_hex, prefs)
                .await
            {
                tracing::warn!(%error, "[lan] video settings send after SAS failed");
            }
        }
        if !state
            .mark_sas_verified_if(&active.serial, active.transport, active.generation)
            .await
        {
            if confirmed.pinned {
                continuity
                    .unpin_lan_fingerprint(&endpoint.fingerprint_hex)
                    .await;
            }
            continuity.stop_lan_matching(Some(confirmed.id), None).await;
            return Err("active session changed during SAS verification".into());
        }
        tracing::info!("[session] SAS fingerprint verified by user");
        return Ok(());
    } else {
        let Some(serial) = continuity.usb_video_serial() else {
            return Err("no active session to verify".into());
        };
        let Some(fingerprint) = continuity.usb_video_fingerprint() else {
            return Err("no active session to verify".into());
        };
        if active.transport != ActiveTransport::Usb || active.serial != serial {
            return Err("no active session to verify".into());
        }
        if state.active_session_snapshot().await.as_ref() != Some(&active) {
            return Err("active session changed during SAS verification".into());
        }
        // USB identity report (#101): register/refresh the device row after
        // SAS verification, then push its persisted prefs if capabilities
        // already arrived.
        let label = serial.clone();
        let saved_prefs = {
            let guard = db_state.db.lock().await;
            if let Some(db) = guard.as_ref() {
                if let Err(e) = db.upsert_paired_device(&fingerprint, &label, "android") {
                    tracing::warn!("[db] failed to register USB paired device: {e}");
                }
                db.get_paired_device(&fingerprint)
                    .ok()
                    .flatten()
                    .and_then(|device| {
                        video_settings_from_prefs(
                            &device.preferred_codec,
                            device.preferred_max_size,
                            device.preferred_max_fps,
                            device.preferred_bitrate_kbps,
                        )
                        .ok()
                    })
            } else {
                None
            }
        };
        if continuity.usb_video_serial().as_deref() != Some(serial.as_str())
            || continuity.usb_video_fingerprint().as_deref() != Some(fingerprint.as_str())
            || state.active_session_snapshot().await.as_ref() != Some(&active)
        {
            return Err("active session changed during SAS verification".into());
        }
        if let (Some(prefs), Some(caps)) =
            (saved_prefs, continuity.video_capabilities_for(&fingerprint))
        {
            if let Ok(effective) = caps.clamp_settings(&prefs) {
                if let Some(sender) = state.control_sender.lock().await.as_ref() {
                    if let Err(error) = sender.send_video_settings(&effective).await {
                        tracing::warn!(%error, "[video] USB settings send after SAS failed");
                    }
                }
            }
        }
        if !state
            .mark_sas_verified_if(&serial, ActiveTransport::Usb, active.generation)
            .await
        {
            return Err("active session changed during SAS verification".into());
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
    renderer: State<'_, Arc<Renderer>>,
    continuity: State<'_, Arc<ContinuityState>>,
    db_state: State<'_, Arc<DatabaseState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let Some(outcome) = stop_session_inner(
        &serial,
        state.inner(),
        Some(renderer.inner().as_ref()),
        continuity.inner(),
        db_state.inner(),
    )
    .await?
    else {
        tracing::debug!("[session] ignored stale reject for {serial}");
        return Ok(());
    };
    tracing::warn!("[session] SAS fingerprint rejected by user for {serial}");
    finish_stop_session(&serial, outcome, &app, true).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn open_db_state(serials: &[&str]) -> (tempfile::TempDir, DatabaseState) {
        let dir = tempfile::tempdir().unwrap();
        let db = openmirror_core::storage::Database::new(dir.path().join("session.db")).unwrap();
        for serial in serials {
            db.record_session_start(serial, "usb").unwrap();
        }
        let state = DatabaseState::new();
        *state.db.lock().await = Some(db);
        (dir, state)
    }

    async fn history_ended(db_state: &DatabaseState, serial: &str) -> bool {
        let guard = db_state.db.lock().await;
        let db = guard.as_ref().unwrap();
        db.list_session_history(10)
            .unwrap()
            .into_iter()
            .find(|row| row.device_id == serial)
            .unwrap()
            .ended_at
            .is_some()
    }

    #[tokio::test]
    async fn sas_verified_and_restore_are_scoped_to_exact_generation() {
        let state = SessionState::new();
        let (previous, generation) = state.begin_session("SERIAL", ActiveTransport::Usb).await;
        assert!(
            state
                .mark_sas_verified_if("SERIAL", ActiveTransport::Usb, generation)
                .await
        );
        assert!(*state.sas_verified.lock().await);
        let (_, newer) = state.begin_session("SERIAL", ActiveTransport::Usb).await;
        assert!(!*state.sas_verified.lock().await);
        assert!(
            !state
                .mark_sas_verified_if("SERIAL", ActiveTransport::Usb, generation)
                .await
        );
        assert!(
            !state
                .mark_sas_verified_if("SERIAL", ActiveTransport::Lan, newer)
                .await
        );
        assert!(
            state
                .mark_sas_verified_if("SERIAL", ActiveTransport::Usb, newer)
                .await
        );
        assert!(state.activate_usb_session("SERIAL", newer).await);
        assert!(!*state.sas_verified.lock().await);
        assert!(!state.activate_usb_session("SERIAL", generation).await);
        // A failed old start must not restore over the newer active owner.
        assert!(
            !state
                .restore_session_if_current("SERIAL", generation, previous.clone())
                .await
        );
        assert_eq!(
            state.active_session_snapshot().await.unwrap().generation,
            newer
        );
        assert!(
            state
                .restore_session_if_current("SERIAL", newer, previous)
                .await
        );
        assert!(state.active_session_snapshot().await.is_none());
    }

    #[tokio::test]
    async fn zero_media_before_desktop_sas_consent() {
        let state = SessionState::new();
        let (_, generation) = state.begin_session("SERIAL", ActiveTransport::Usb).await;
        assert!(
            !state
                .sas_verified_for("SERIAL", ActiveTransport::Usb, generation)
                .await,
            "no media is authorized before desktop SAS verification"
        );
        assert!(
            state
                .mark_sas_verified_if("SERIAL", ActiveTransport::Usb, generation)
                .await
        );
        assert!(
            state
                .sas_verified_for("SERIAL", ActiveTransport::Usb, generation)
                .await
        );
        assert!(
            !state
                .sas_verified_for("SERIAL", ActiveTransport::Usb, generation + 1)
                .await
        );
        assert!(
            !state
                .sas_verified_for("SERIAL", ActiveTransport::Lan, generation)
                .await
        );
    }

    #[tokio::test]
    async fn verify_without_active_session_stays_unverified() {
        let state = SessionState::new();
        let continuity = ContinuityState::new();
        let db_state = DatabaseState::new();
        assert!(verify_fingerprint_inner(&state, &continuity, &db_state)
            .await
            .is_err());
        assert!(!*state.sas_verified.lock().await);
    }

    #[tokio::test]
    async fn verify_with_usb_identity_marks_verified() {
        let state = SessionState::new();
        state.begin_session("SERIAL", ActiveTransport::Usb).await;
        let continuity = ContinuityState::new();
        let db_state = DatabaseState::new();
        continuity.store_usb_video_identity("SERIAL", "0011223344556677");
        verify_fingerprint_inner(&state, &continuity, &db_state)
            .await
            .expect("USB identity present");
        assert!(*state.sas_verified.lock().await);
    }

    #[tokio::test]
    async fn stale_stop_leaves_active_usb_session_state_unchanged() {
        let (dir, db_state) = open_db_state(&["USB-A"]).await;
        let state = SessionState::new();
        state.begin_session("USB-A", ActiveTransport::Usb).await;
        *state.sas_verified.lock().await = true;
        state.set_active_port(Some(7100)).await;
        state.set_resolution(1920, 1080).await;
        state.set_last_error("timeout").await;
        state
            .touch_starts
            .lock()
            .await
            .insert(("USB-A".into(), 1), (1.0, 2.0));
        state
            .multi_touch_pointers
            .lock()
            .await
            .insert(("USB-A".into(), 1), (3.0, 4.0));
        let reader = tokio::spawn(std::future::pending::<()>());
        let reader_abort = reader.abort_handle();
        *state.reader_task.lock().await = Some(reader);
        ACTIVE_SERIALS.lock().unwrap().insert("USB-A".into());
        let continuity = ContinuityState::new();
        continuity.usb_connected("USB-A");

        let outcome = stop_session_inner("STALE-SERIAL", &state, None, &continuity, &db_state)
            .await
            .unwrap();
        assert!(outcome.is_none());
        assert!(state.is_active_serial("USB-A").await);
        assert!(*state.sas_verified.lock().await);
        assert_eq!(state.active_port().await, Some(7100));
        assert_eq!(*state.resolution.lock().await, Some((1920, 1080)));
        assert_eq!(state.last_error().await.as_deref(), Some("timeout"));
        assert!(state
            .touch_starts
            .lock()
            .await
            .contains_key(&("USB-A".into(), 1)));
        assert!(state
            .multi_touch_pointers
            .lock()
            .await
            .contains_key(&("USB-A".into(), 1)));
        assert!(!reader_abort.is_finished());
        assert!(ACTIVE_SERIALS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains("USB-A"));
        assert_eq!(continuity.handoff_snapshot().0, "usb_active");
        assert!(!history_ended(&db_state, "USB-A").await);

        let cleaned = stop_session_inner("USB-A", &state, None, &continuity, &db_state)
            .await
            .unwrap();
        assert!(cleaned.is_some());
        drop(dir);
    }

    #[tokio::test]
    async fn matching_stop_clears_the_intended_usb_session_only() {
        let (dir, db_state) = open_db_state(&["USB-A", "USB-B"]).await;
        let state = SessionState::new();
        state.begin_session("USB-A", ActiveTransport::Usb).await;
        *state.sas_verified.lock().await = true;
        state.set_active_port(Some(7100)).await;
        state.set_resolution(1080, 1920).await;
        state.set_last_error("protocol_error").await;
        {
            let mut starts = state.touch_starts.lock().await;
            starts.insert(("USB-A".into(), 1), (1.0, 2.0));
            starts.insert(("USB-B".into(), 1), (5.0, 6.0));
        }
        {
            let mut multi = state.multi_touch_pointers.lock().await;
            multi.insert(("USB-A".into(), 1), (3.0, 4.0));
            multi.insert(("USB-B".into(), 1), (7.0, 8.0));
        }
        let reader = tokio::spawn(std::future::pending::<()>());
        let reader_abort = reader.abort_handle();
        *state.reader_task.lock().await = Some(reader);
        {
            let mut active = ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner());
            active.insert("USB-A".into());
            active.insert("USB-B".into());
        }
        let continuity = ContinuityState::new();
        continuity.usb_connected("USB-A");

        let outcome = stop_session_inner("USB-A", &state, None, &continuity, &db_state)
            .await
            .unwrap()
            .expect("matching stop must tear down");
        assert_eq!(outcome.transport, ActiveTransport::Usb);
        assert!(outcome.handoff.iter().any(|p| p.handoff == "idle"));
        assert!(!state.is_active_serial("USB-A").await);
        assert!(!*state.sas_verified.lock().await);
        assert_eq!(state.active_port().await, None);
        assert_eq!(*state.resolution.lock().await, None);
        assert_eq!(state.last_error().await, None);
        assert!(state.reader_task.lock().await.is_none());
        assert!(reader_abort.is_finished());
        {
            let starts = state.touch_starts.lock().await;
            assert!(!starts.contains_key(&("USB-A".into(), 1)));
            assert!(starts.contains_key(&("USB-B".into(), 1)));
        }
        {
            let multi = state.multi_touch_pointers.lock().await;
            assert!(!multi.contains_key(&("USB-A".into(), 1)));
            assert!(multi.contains_key(&("USB-B".into(), 1)));
        }
        {
            let active = ACTIVE_SERIALS.lock().unwrap_or_else(|e| e.into_inner());
            assert!(!active.contains("USB-A"));
            assert!(active.contains("USB-B"));
            drop(active);
            ACTIVE_SERIALS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove("USB-B");
        }
        assert!(history_ended(&db_state, "USB-A").await);
        assert!(!history_ended(&db_state, "USB-B").await);
        assert_eq!(continuity.handoff_snapshot().0, "idle");
        drop(dir);
    }
}
