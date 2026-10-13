// Session management commands: start/stop USB, iOS USB, and WiFi sessions.

use std::sync::Arc;

use tauri::Emitter;
use tauri::State;

use openmirror_core::transport::adb;
use openmirror_core::transport::Transport;

use crate::render::Renderer;

use super::{ControlSender, SessionState, ACTIVE_SERIALS};

/// Serial of the session whose audit row is open, if any (G2②: lets Settings
/// offer "Revoke & disconnect" for the live session — USB and WiFi alike).
#[tauri::command]
#[specta::specta]
pub async fn active_session_serial(
    state: State<'_, SessionState>,
) -> Result<Option<String>, String> {
    Ok(state.active_serial.lock().await.clone())
}

/// Stop an active mirroring session.
///
/// `reason` lands in the audit row's `disconnect_reason` (G4-a): the
/// frontend passes `"user_stop"` from toolbar Disconnect / revoke-and-
/// disconnect and `"auto_pause"` from idle auto-pause; the readers pass
/// `"connection_lost"`, `reject_fingerprint` passes `"sas_rejected"`.
#[tauri::command]
#[specta::specta]
pub async fn stop_session(
    serial: String,
    reason: Option<String>,
    state: State<'_, SessionState>,
    database_state: State<'_, Arc<super::DatabaseState>>,
) -> Result<(), String> {
    // Disconnect reasons are a documented 4-value vocabulary (privacy
    // reviewer 💭: the arg is renderer-controlled free text) — anything
    // else degrades to None (unknown) instead of landing in the audit log.
    const REASON_VOCAB: [&str; 4] = ["user_stop", "auto_pause", "connection_lost", "sas_rejected"];
    let reason: Option<String> = reason.filter(|r| REASON_VOCAB.contains(&r.as_str()));

    // Abort reader task if running
    if let Some(handle) = state.reader_task.lock().await.take() {
        handle.abort();
        tracing::info!("[session] aborted reader task for {serial}");
    }

    // Clear the encrypted control sender. For WiFi, send CONNECTION_CLOSE
    // first: dropping the Arc alone leaves the device waiting out its idle
    // timeout while it keeps streaming into the void (appsec follow-up —
    // disconnect() is the Transport close; QUIC issues close now).
    if let Some(ControlSender::Wifi(transport)) = state.control_sender.lock().await.take() {
        transport.lock().await.disconnect();
        tracing::info!("[session] closed WiFi QUIC connection for {serial}");
    }

    // Reset SAS verification for next session
    *state.sas_verified.lock().await = false;

    // Clear WiFi session state
    *state.current_serial.lock().await = None;
    *state.peer_pubkey.lock().await = None;
    *state.active_serial.lock().await = None;

    // Clean up touch tracking
    let mut starts = state.touch_starts.lock().await;
    starts.retain(|(s, _), _| s != &serial);

    // Close any open session in DB. The abort above kills the reader before
    // its own close block runs, so this fallback is the real closer for user
    // stops and auto-pause — it now carries stats + reason too (G4-a: the
    // shared counters survive the abort, unlike the reader's locals).
    // Lock order (code-reviewer): take the id and DROP the guard before
    // touching `db` — the start paths hold `db` while writing this same
    // field, so holding both in the other order here is an ABBA deadlock.
    let maybe_session_id = state.current_session_id.lock().await.take();
    if let Some(session_id) = maybe_session_id {
        let db_lock = database_state.db.lock().await;
        if let Some(db) = db_lock.as_ref() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64;
            let bytes = state
                .session_bytes
                .load(std::sync::atomic::Ordering::Relaxed);
            let frames = state
                .session_frames
                .load(std::sync::atomic::Ordering::Relaxed);
            let _ = db
                .update_session_end(
                    &session_id,
                    now,
                    bytes as i64,
                    frames as i64,
                    reason.as_deref(),
                )
                .map_err(|e| tracing::warn!("[db] stop_session fallback failed: {e}"));
        }
    }

    // Kill the ADB forward to disconnect the transport. 5s cap: a wedged
    // adb server must not hang stop_session with the serial still active.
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

    // Mark session as inactive
    ACTIVE_SERIALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&serial);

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
    database_state: State<'_, Arc<super::DatabaseState>>,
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
        // Designed idempotency path, not a fault: StrictMode remount and the
        // stall watchdog's epoch bump (SessionView reconnect) both call this
        // against a live session on purpose. WARN spammed the boot log and
        // read as a failure loop during device testing.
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
    // ponytail: 120s deadline — user may need time to grant permission on phone
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let mut attempt = 0;
    let mut r: Arc<Renderer>;
    let session_id = uuid::Uuid::new_v4().to_string();
    loop {
        attempt += 1;
        tracing::info!("[diag] attempt {attempt}: trying to connect to port {port}");
        // Cap each attempt by the remaining 120s budget: a silent-but-
        // accepting forward stalls the pubkey exchange indefinitely, holding
        // the ACTIVE_SERIALS guard (the zombie class this loop's guard
        // release exists to prevent).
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
                    // Never release the session guard silently — an unlogged
                    // release here looked like a zombie session in the field.
                    tracing::warn!("[diag] first-frame feed_nal failed: {e}");
                    release_guard!();
                    format!("feed_nal: {e}")
                })?;
                // Store encrypted control writer for input handlers
                *state.control_sender.lock().await = Some(ControlSender::Usb(writer.clone()));
                // Keep writer alive to prevent TCP write-half from closing
                let _keep_writer_alive = writer;

                // Query and cache device resolution for scroll calculations.
                // 10s cap: a stalled exec: probe must not hold the
                // ACTIVE_SERIALS guard forever (the zombie-session class the
                // Err below exists to release).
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
                        // Mirror wifi.rs: drop the stored write half too — a
                        // live control_sender outlives the guard release and
                        // keeps the TCP session dangling (zombie class).
                        *state.control_sender.lock().await = None;
                        release_guard!();
                        return Err(format!("failed to query device resolution: {e}"));
                    }
                }

                // Wire session lifecycle: insert session into DB
                let session_id_for_db = {
                    let db_lock = database_state.db.lock().await;
                    match db_lock.as_ref() {
                        Some(db) => {
                            let session =
                                openmirror_core::storage::sessions::MirrorSession::starting(
                                    session_id.clone(),
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_secs() as i64,
                                    serial.clone(),
                                    "usb",
                                    "adb",
                                    sas.clone(), // using SAS fingerprint
                                );
                            match db.insert_session(&session) {
                                Ok(_) => {
                                    tracing::info!(
                                        "[db] session {} started for {}",
                                        session.id,
                                        serial
                                    );
                                    *state.current_session_id.lock().await =
                                        Some(session.id.clone());
                                    *state.active_serial.lock().await = Some(serial.clone());
                                    // G4-a: fresh counters for this audit row
                                    state
                                        .session_bytes
                                        .store(0, std::sync::atomic::Ordering::Relaxed);
                                    state
                                        .session_frames
                                        .store(0, std::sync::atomic::Ordering::Relaxed);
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
                let db_state_clone = database_state.inner().clone();
                let serial_clone = serial.clone();
                // G4-a: shared counters — `stop_session`'s fallback reads these
                // after the abort kills this task (locals would die with it).
                let bytes_counter = state.session_bytes.clone();
                let frames_counter = state.session_frames.clone();
                let app_handle = app.clone();
                let reader_handle = tokio::spawn(async move {
                    let _keep_writer = _keep_writer_alive; // move into task to keep alive
                    tracing::info!("[diag] reader task started");
                    let mut frame_count: u64 = 0;
                    loop {
                        match reader.read_frame().await {
                            Ok((seq, ts, width, height, _is_keyframe, data)) => {
                                frame_count += 1;
                                frames_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                bytes_counter.fetch_add(
                                    data.len() as u64,
                                    std::sync::atomic::Ordering::Relaxed,
                                );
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
                    let bytes_received = bytes_counter.load(std::sync::atomic::Ordering::Relaxed);
                    tracing::warn!("[diag] reader task ended after {frame_count} frames");
                    // Update session end in DB — the loop only exits on a read
                    // error (device gone / socket closed), so the reason is
                    // honest: connection_lost (G4-a).
                    if let Some(s_id) = session_id_for_db {
                        let db_lock = db_state_clone.db.lock().await;
                        if let Some(db) = db_lock.as_ref() {
                            let now = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs() as i64;
                            if let Err(e) = db.update_session_end(
                                &s_id,
                                now,
                                bytes_received as i64,
                                frame_count as i64,
                                Some("connection_lost"),
                            ) {
                                tracing::warn!("[db] update_session_end failed: {e}");
                            } else {
                                tracing::info!(
                                    "[db] session {s_id} ended: {bytes_received}B, {frame_count}frames"
                                );
                            }
                        }
                    }
                    // Device test 2026-10-11: frame silence is NOT death —
                    // MediaProjection legitimately goes quiet on a static
                    // screen (the old 2s frame-gap watchdog fired false
                    // "Connection lost" + reconnect churn on every idle
                    // phone). This loop exits ONLY on real transport death
                    // (EOF/IO error; a user stop ABORTS the task, running no
                    // code here), so this event is the frontend's single
                    // source of truth for "connection lost".
                    let _ = app_handle.emit("session:ended", &serial_clone);
                    ACTIVE_SERIALS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&serial_clone);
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
            return Err("timed out waiting for video stream (120s)".into());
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
    stop_session(serial, Some("sas_rejected".into()), state, database_state).await
}
