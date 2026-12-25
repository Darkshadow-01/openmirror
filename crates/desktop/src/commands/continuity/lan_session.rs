use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openmirror_core::crypto::keystore::IdentityStore;
use openmirror_core::discovery::pairing::{
    expected_peer, KeychainPeerPins, PairingSession, PeerPinStore,
};
use openmirror_core::discovery::qr_pairing::{
    now_ms, QrPairingMode, QrPairingOffer, QR_PAIRING_DEFAULT_TTL_MS,
    QR_PAIRING_MAX_FAILED_ATTEMPTS,
};
use openmirror_core::discovery::{discovery_fingerprint, LanEndpoint, Platform};
use openmirror_core::error::TransportError;
use openmirror_core::protocol::continuity::{
    validate_file_name, FileResume, Heartbeat, QuickReply, VideoCapabilities, VideoSettings,
    ABR_MAX_RTT_US, CAPABILITY_AUDIO, CAPABILITY_CONTROL, CAPABILITY_FILE_TRANSFER,
    CAPABILITY_CLIPBOARD, CAPABILITY_NOTIFICATIONS, FRAME_TYPE_AUDIO, FRAME_TYPE_FILE_RESUME,
    FRAME_TYPE_HEARTBEAT, FRAME_TYPE_VIDEO_CAPABILITIES, STREAM_ID_AUDIO, STREAM_ID_FILE_TRANSFER,
    STREAM_ID_HANDSHAKE, STREAM_ID_VIDEO,
};
#[cfg(test)]
use openmirror_core::protocol::continuity::KNOWN_CAPABILITIES;
use openmirror_core::protocol::control::{validate_clipboard_text, ControlEvent};
use openmirror_core::protocol::frame::FrameType;
use openmirror_core::storage::paired_devices::DEFAULT_DEVICE_PERMISSIONS;
use openmirror_core::transport::quic::{connect, IncomingFrame, QuicConfig, QuicTransport};
use openmirror_core::transport::Transport;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, MissedTickBehavior};

use crate::audio::{AudioRuntime, AudioSession};

use super::transfers::{
    emit_transfer, handle_incoming_file_frame, transfer_update, ActiveSend, PendingFile,
    SendOutcome,
};
use super::{
    dispatch_incoming, dispatch_video_frame, video_settings_from_prefs, ContinuityState,
    DatabaseState, LanEvent, LanPairingPayload, LanPairingQrPayload, VideoCapabilitiesPayload,
    EVENT_CLIPBOARD_REMOTE, EVENT_NOTIFICATION_RECEIVED, EVENT_TRANSFER_UPDATE,
    EVENT_TRANSPORT_HANDOFF, EVENT_VIDEO_CAPABILITIES,
};

pub(super) const DISPLAY_NAME: &str = "OpenMirror Desktop";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const FALLBACK_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
const COMMAND_QUEUE: usize = 16;
const EVENT_QUEUE: usize = 64;
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
const PLAYBACK_TICK: Duration = Duration::from_millis(20);
const PENDING_HEARTBEATS: usize = 8;
const SEND_TICK: Duration = Duration::from_millis(5);

enum LanCommand {
    ConfirmSas(oneshot::Sender<Result<(), String>>),
    Control {
        events: Vec<ControlEvent>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Clipboard {
        text: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    NotificationReply {
        id: u64,
        text: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// Wake the loop to pick up newly queued/resumed outgoing files.
    Pump,
    /// Apply validated per-device video settings live (#101).
    VideoSettings {
        settings: VideoSettings,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Stop,
}

pub(super) struct LanHandle {
    cmd_tx: mpsc::Sender<LanCommand>,
    task: tokio::task::JoinHandle<()>,
    pairing: PairingSession,
    trusted: bool,
    fingerprint: String,
}

impl LanHandle {
    pub(super) fn is_closed(&self) -> bool {
        self.cmd_tx.is_closed()
    }
}

impl ContinuityState {
    /// Confirm the SAS of a pending first pairing: pins the peer key in the
    /// OS keychain and unlocks the LAN data channels. Returns the paired
    /// endpoint so the caller can register it; `None` when no LAN session
    /// exists (USB-only `verify_fingerprint`).
    pub async fn confirm_sas(&self) -> Result<Option<LanEndpoint>, String> {
        let mut guard = self.inner.lock().await;
        let Some(handle) = guard.as_mut() else {
            return Ok(None);
        };
        if !handle.trusted {
            let pairing = handle.pairing.clone();
            tokio::task::spawn_blocking(move || pairing.confirm(&KeychainPeerPins, true))
                .await
                .map_err(|e| format!("pairing task failed: {e}"))?
                .map_err(|e| e.to_string())?;
            handle.trusted = true;
        }
        let endpoint = handle.pairing.endpoint().clone();
        let (tx, rx) = oneshot::channel();
        handle
            .cmd_tx
            .send(LanCommand::ConfirmSas(tx))
            .await
            .map_err(|_| "LAN session is not running".to_string())?;
        drop(guard);
        let result = rx.await.map_err(|_| "LAN session closed".to_string())?;
        if result.is_ok() {
            self.set_unlocked(true);
            self.pump_lan().await;
            if let Some(prefs) = self.lan_video_prefs_for(&endpoint.fingerprint_hex) {
                if let Err(error) = self
                    .send_lan_video_settings(&endpoint.fingerprint_hex, prefs)
                    .await
                {
                    tracing::warn!(%error, "[lan] deferred video settings send failed");
                }
            }
        }
        result?;
        Ok(Some(endpoint))
    }

    /// Install the single active LAN leg: spawns its runtime task and stores
    /// the command handle. The caller stops any previous leg first.
    #[cfg(test)]
    pub(crate) async fn install_lan(
        self: &Arc<Self>,
        transport: QuicTransport,
        pairing: PairingSession,
        trusted: bool,
        fingerprint: String,
        event_tx: mpsc::Sender<LanEvent>,
    ) {
        self.install_lan_with_permissions(
            transport,
            pairing,
            trusted,
            fingerprint,
            KNOWN_CAPABILITIES,
            event_tx,
        )
        .await;
    }

    /// Install a LAN leg with the paired device's persisted feature switches.
    pub(crate) async fn install_lan_with_permissions(
        self: &Arc<Self>,
        transport: QuicTransport,
        pairing: PairingSession,
        trusted: bool,
        fingerprint: String,
        permissions: u32,
        event_tx: mpsc::Sender<LanEvent>,
    ) {
        self.set_unlocked(trusted);
        self.set_active_permissions(&fingerprint, permissions);
        let (cmd_tx, cmd_rx) = mpsc::channel(COMMAND_QUEUE);
        let task = tokio::spawn(run_lan_session(
            transport,
            fingerprint.clone(),
            cmd_rx,
            event_tx,
            self.clone(),
        ));
        *self.inner.lock().await = Some(LanHandle {
            cmd_tx,
            task,
            pairing,
            trusted,
            fingerprint,
        });
    }

    /// True when an unlocked LAN leg is installed and its runtime task is still
    /// alive, so USB loss can fall back without dropping the session.
    pub async fn has_live_lan(&self) -> bool {
        let guard = self.inner.lock().await;
        guard
            .as_ref()
            .is_some_and(|handle| handle.trusted && !handle.cmd_tx.is_closed())
    }

    /// Stop the LAN leg (reject SAS, or replace on a new pairing).
    pub async fn stop_lan(&self) {
        self.set_unlocked(false);
        self.clear_lan_metrics();
        *self.lan_target.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.clear_active_permissions();
        let Some(handle) = self.inner.lock().await.take() else {
            return;
        };
        let _ = handle.cmd_tx.send(LanCommand::Stop).await;
        let _ = tokio::time::timeout(STOP_TIMEOUT, handle.task).await;
    }

    /// Send one input sequence over the active LAN control channel. Returns
    /// `Ok(false)` when no LAN leg is installed so the caller can use the USB
    /// control sender; a failed LAN send is returned as `Err` (no silent
    /// fallback across transports).
    pub async fn send_control(&self, events: &[ControlEvent]) -> Result<bool, String> {
        if !self.allows(CAPABILITY_CONTROL) {
            return Err("control is disabled for this device".into());
        }
        let guard = self.inner.lock().await;
        let Some(handle) = guard.as_ref() else {
            return Ok(false);
        };
        let (tx, rx) = oneshot::channel();
        handle
            .cmd_tx
            .send(LanCommand::Control {
                events: events.to_vec(),
                reply: tx,
            })
            .await
            .map_err(|_| "LAN session is not running".to_string())?;
        drop(guard);
        rx.await.map_err(|_| "LAN session closed".to_string())??;
        Ok(true)
    }

    /// Apply settings live when the active LAN leg belongs to `fingerprint`.
    /// `Ok(false)` means a different/no LAN leg is active (no-op).
    pub async fn send_lan_video_settings(
        &self,
        fingerprint: &str,
        settings: VideoSettings,
    ) -> Result<bool, String> {
        self.set_lan_video_prefs(fingerprint, settings.clone());
        // Wait for the device's capability report before transmitting; the
        // runtime sends the stored selection as soon as it arrives.
        let Some(caps) = self.video_capabilities_for(fingerprint) else {
            return Ok(false);
        };
        let effective = caps
            .clamp_settings(&settings)
            .map_err(|e| e.to_string())?;
        let guard = self.inner.lock().await;
        let Some(handle) = guard.as_ref() else {
            return Ok(false);
        };
        if handle.fingerprint != fingerprint || !self.is_unlocked() {
            return Ok(false);
        }
        let (tx, rx) = oneshot::channel();
        handle
            .cmd_tx
            .send(LanCommand::VideoSettings {
                settings: effective,
                reply: tx,
            })
            .await
            .map_err(|_| "LAN session is not running".to_string())?;
        drop(guard);
        rx.await.map_err(|_| "LAN session closed".to_string())??;
        Ok(true)
    }

    pub async fn send_clipboard(&self, text: String) -> Result<(), String> {
        validate_clipboard_text(&text).map_err(|e| e.to_string())?;
        if !self.allows(CAPABILITY_CLIPBOARD) {
            return Err("clipboard is disabled for this device".into());
        }
        self.note_outgoing_clipboard(&text);
        let guard = self.inner.lock().await;
        let handle = guard
            .as_ref()
            .ok_or_else(|| "no active LAN session".to_string())?;
        let (tx, rx) = oneshot::channel();
        handle
            .cmd_tx
            .send(LanCommand::Clipboard { text, reply: tx })
            .await
            .map_err(|_| "LAN session is not running".to_string())?;
        drop(guard);
        rx.await.map_err(|_| "LAN session closed".to_string())?
    }

    pub async fn send_file(
        &self,
        ui_id: String,
        file_name: String,
        data: Vec<u8>,
        sha256: [u8; 32],
    ) -> Result<(), String> {
        validate_file_name(&file_name).map_err(|e| e.to_string())?;
        if !self.allows(CAPABILITY_FILE_TRANSFER) {
            return Err("file transfer is disabled for this device".into());
        }
        if ui_id.is_empty() || ui_id.len() > 128 || ui_id.chars().any(char::is_control) {
            return Err("invalid transfer id".into());
        }
        let transfer_id = self.next_transfer_id.fetch_add(1, Ordering::Relaxed);
        self.queue_transfer(PendingFile {
            ui_id,
            transfer_id,
            file_name,
            data,
            sha256,
            offset: 0,
        })?;
        self.pump_lan().await;
        Ok(())
    }

    /// Wake the active LAN loop so queued or resumed transfers start promptly.
    pub(super) async fn pump_lan(&self) {
        let guard = self.inner.lock().await;
        if let Some(handle) = guard.as_ref() {
            let _ = handle.cmd_tx.try_send(LanCommand::Pump);
        }
    }

    pub async fn send_notification_reply(&self, id: u64, text: String) -> Result<(), String> {
        let quick_reply = QuickReply {
            notification_id: id,
            text: text.clone(),
        };
        quick_reply.validate().map_err(|e| e.to_string())?;
        if !self.allows(CAPABILITY_NOTIFICATIONS) {
            return Err("notifications are disabled for this device".into());
        }
        let guard = self.inner.lock().await;
        let handle = guard
            .as_ref()
            .ok_or_else(|| "no active LAN session".to_string())?;
        let (tx, rx) = oneshot::channel();
        handle
            .cmd_tx
            .send(LanCommand::NotificationReply {
                id,
                text,
                reply: tx,
            })
            .await
            .map_err(|_| "LAN session is not running".to_string())?;
        drop(guard);
        rx.await.map_err(|_| "LAN session closed".to_string())?
    }
}

async fn forward_events(mut rx: mpsc::Receiver<LanEvent>, app: AppHandle) {
    while let Some(event) = rx.recv().await {
        match event {
            LanEvent::Handoff(payload) => {
                let _ = app.emit(EVENT_TRANSPORT_HANDOFF, payload);
            }
            LanEvent::Clipboard(payload) => {
                let _ = app.emit(EVENT_CLIPBOARD_REMOTE, payload);
            }
            LanEvent::Notification(payload) => {
                let _ = app.emit(EVENT_NOTIFICATION_RECEIVED, payload);
            }
            LanEvent::Transfer(payload) => {
                let _ = app.emit(EVENT_TRANSFER_UPDATE, payload);
            }
            LanEvent::VideoCapabilities(payload) => {
                let _ = app.emit(EVENT_VIDEO_CAPABILITIES, payload);
            }
        }
    }
}

enum Step {
    Frame(Result<IncomingFrame, TransportError>),
    Command(Option<LanCommand>),
    Heartbeat,
    Playback,
    Send,
}

/// #101: commit an authenticated LAN capability report, emit it to the UI,
/// and optionally send the persisted per-device prefs clamped to it.
async fn commit_lan_video_capabilities(
    transport: &QuicTransport,
    continuity: &ContinuityState,
    event_tx: &mpsc::Sender<LanEvent>,
    fingerprint: &str,
    caps: VideoCapabilities,
    send_prefs: bool,
) -> bool {
    continuity.store_video_capabilities(fingerprint, caps.clone());
    let mut payload = VideoCapabilitiesPayload::from(&caps);
    payload.fingerprint = Some(fingerprint.to_string());
    if event_tx
        .send(LanEvent::VideoCapabilities(payload))
        .await
        .is_err()
    {
        return false;
    }
    if send_prefs {
        if let Some(prefs) = continuity.lan_video_prefs_for(fingerprint) {
            if let Ok(effective) = caps.clamp_settings(&prefs) {
                if let Err(error) = transport.send_video_settings(&effective).await {
                    tracing::warn!(%error, "[lan] video settings send failed");
                }
            }
        }
    }
    true
}

async fn send_audio_feedback(
    transport: &QuicTransport,
    audio: &mut AudioSession,
    runtime: &AudioRuntime,
    rtt_us: u32,
    continuity: &ContinuityState,
) {
    let feedback = audio.feedback(runtime, rtt_us);
    continuity.set_abr_bitrate_kbps(feedback.target_bitrate_kbps);
    if let Err(error) = transport.send_abr_feedback(&feedback).await {
        tracing::debug!(%error, "[lan] ABR feedback send failed");
    }
}

/// Owns the LAN transport for one session: reads frames, answers commands,
/// plays encrypted Opus audio on a 20 ms cadence, runs heartbeat/ABR feedback,
/// and emits `transport:handoff` `idle` when the leg drops.
async fn run_lan_session(
    mut transport: QuicTransport,
    fingerprint: String,
    mut cmd_rx: mpsc::Receiver<LanCommand>,
    event_tx: mpsc::Sender<LanEvent>,
    continuity: Arc<ContinuityState>,
) {
    let mut audio = AudioSession::new();
    let mut heartbeat_tick = tokio::time::interval(HEARTBEAT_INTERVAL);
    heartbeat_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut playback_tick = tokio::time::interval(PLAYBACK_TICK);
    playback_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut send_tick = tokio::time::interval(SEND_TICK);
    send_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut pending_heartbeats: VecDeque<(u64, Instant)> = VecDeque::new();
    let mut last_rtt_us: u32 = 0;
    continuity.clear_lan_metrics();
    let mut active: Option<ActiveSend> = None;
    // #101: capability reports received before SAS confirmation are held in
    // this session task and committed only once the session is unlocked.
    let mut pending_video_capabilities: Option<VideoCapabilities> = None;

    loop {
        if active.is_none()
            && continuity.is_unlocked()
            && continuity.allows(CAPABILITY_FILE_TRANSFER)
        {
            if let Some(pending) = continuity.take_next_pending() {
                let ui_id = pending.ui_id.clone();
                let file_name = pending.file_name.clone();
                let size = pending.data.len() as u64;
                let offset = pending.offset;
                match ActiveSend::start(&transport, pending, &event_tx).await {
                    Ok(send) => active = Some(send),
                    Err(error) => {
                        emit_transfer(
                            &event_tx,
                            transfer_update(
                                &ui_id,
                                &file_name,
                                size,
                                offset,
                                "error",
                                Some(error),
                                None,
                            ),
                        )
                        .await;
                    }
                }
            }
        }
        let step = tokio::select! {
            frame = transport.recv() => Step::Frame(frame),
            command = cmd_rx.recv() => Step::Command(command),
            _ = heartbeat_tick.tick() => Step::Heartbeat,
            _ = playback_tick.tick() => Step::Playback,
            _ = send_tick.tick(), if active.is_some() => Step::Send,
        };
        match step {
            Step::Frame(Ok(frame)) => {
                if frame.stream_id == STREAM_ID_HANDSHAKE
                    && frame.frame_type == FRAME_TYPE_HEARTBEAT
                {
                    if let Ok(heartbeat) = Heartbeat::decode(&frame.payload) {
                        if let Some(reply_to) = heartbeat.reply_to {
                            if let Some(index) = pending_heartbeats
                                .iter()
                                .position(|(seq, _)| *seq == reply_to)
                            {
                                if let Some((_, sent_at)) = pending_heartbeats.remove(index) {
                                    last_rtt_us =
                                        sent_at.elapsed().as_micros().min(ABR_MAX_RTT_US as u128)
                                            as u32;
                                    continuity.set_last_rtt_us(last_rtt_us);
                                }
                            }
                        } else if let Err(error) =
                            transport.send_heartbeat_reply(heartbeat.seq).await
                        {
                            tracing::debug!(%error, "[lan] heartbeat reply failed");
                        }
                    }
                } else if frame.stream_id == STREAM_ID_AUDIO && frame.frame_type == FRAME_TYPE_AUDIO
                {
                    if !continuity.allows(CAPABILITY_AUDIO) {
                        continue;
                    }
                    audio.accept_frame(&frame.payload, &continuity.audio);
                    if audio.wants_feedback() {
                        send_audio_feedback(
                            &transport,
                            &mut audio,
                            &continuity.audio,
                            last_rtt_us,
                            &continuity,
                        )
                        .await;
                    }
                } else if frame.stream_id == STREAM_ID_VIDEO
                    && frame.frame_type == FrameType::VideoFrame as u32
                {
                    dispatch_video_frame(&frame, &continuity);
                } else if frame.stream_id == STREAM_ID_HANDSHAKE
                    && frame.frame_type == FRAME_TYPE_VIDEO_CAPABILITIES
                {
                    // #101: stream-0 capability report; validate fail-closed.
                    // Before SAS confirmation it is untrusted and must not
                    // mutate shared state or reach the UI.
                    let Ok(caps) = VideoCapabilities::decode(&frame.payload) else {
                        tracing::warn!("[lan] rejected malformed video capabilities");
                        continue;
                    };
                    if !continuity.is_unlocked() {
                        pending_video_capabilities = Some(caps);
                        continue;
                    }
                    if !commit_lan_video_capabilities(
                        &transport,
                        &continuity,
                        &event_tx,
                        &fingerprint,
                        caps,
                        true,
                    )
                    .await
                    {
                        break;
                    }
                } else if frame.stream_id == STREAM_ID_FILE_TRANSFER
                    && frame.frame_type == FRAME_TYPE_FILE_RESUME
                {
                    if !continuity.allows(CAPABILITY_FILE_TRANSFER) {
                        continue;
                    }
                    if let (Some(send), Ok(resume)) =
                        (active.as_mut(), FileResume::decode(&frame.payload))
                    {
                        if send.on_resume(&resume) {
                            emit_transfer(
                                &event_tx,
                                transfer_update(
                                    send.ui_id(),
                                    send.file_name(),
                                    send.total_size(),
                                    send.offset(),
                                    "transferring",
                                    None,
                                    None,
                                ),
                            )
                            .await;
                        }
                    }
                    continue;
                } else if frame.stream_id == STREAM_ID_FILE_TRANSFER {
                    if continuity.allows(CAPABILITY_FILE_TRANSFER) {
                        handle_incoming_file_frame(&mut transport, frame, &continuity, &event_tx)
                            .await;
                    }
                    continue;
                } else if let Some(event) =
                    dispatch_incoming(frame, &continuity.handoff, &fingerprint, &continuity)
                {
                    if event_tx.send(event).await.is_err() {
                        break;
                    }
                }
            }
            Step::Frame(Err(error)) => {
                tracing::info!("[lan] session ended: {error}");
                break;
            }
            Step::Command(Some(LanCommand::ConfirmSas(reply))) => {
                let result = transport.confirm_sas().await.map_err(|e| e.to_string());
                let mut event_closed = false;
                if result.is_ok() {
                    if let Some(caps) = pending_video_capabilities.take() {
                        event_closed = !commit_lan_video_capabilities(
                            &transport,
                            &continuity,
                            &event_tx,
                            &fingerprint,
                            caps,
                            false,
                        )
                        .await;
                    }
                }
                let _ = reply.send(result);
                if event_closed {
                    break;
                }
            }
            Step::Command(Some(LanCommand::Control { events, reply })) => {
                let mut result = Ok(());
                for event in &events {
                    if let Err(error) = transport.send_control(event).await {
                        result = Err(error.to_string());
                        break;
                    }
                }
                let _ = reply.send(result);
            }
            Step::Command(Some(LanCommand::Clipboard { text, reply })) => {
                let result = transport
                    .send_clipboard(&text)
                    .await
                    .map_err(|e| e.to_string());
                let _ = reply.send(result);
            }
            Step::Command(Some(LanCommand::NotificationReply { id, text, reply })) => {
                let result = transport
                    .send_notification_reply(&QuickReply {
                        notification_id: id,
                        text,
                    })
                    .await
                    .map_err(|e| e.to_string());
                let _ = reply.send(result);
            }
            Step::Command(Some(LanCommand::VideoSettings { settings, reply })) => {
                let result = if continuity.is_unlocked() {
                    transport
                        .send_video_settings(&settings)
                        .await
                        .map_err(|e| e.to_string())
                } else {
                    Err("LAN session is not authorized".to_string())
                };
                let _ = reply.send(result);
            }
            Step::Command(Some(LanCommand::Pump)) => {}
            Step::Command(Some(LanCommand::Stop)) | Step::Command(None) => break,
            Step::Heartbeat => match transport.send_heartbeat_seq().await {
                Ok(seq) => {
                    pending_heartbeats.push_back((seq, Instant::now()));
                    while pending_heartbeats.len() > PENDING_HEARTBEATS {
                        pending_heartbeats.pop_front();
                    }
                }
                Err(error) => tracing::debug!(%error, "[lan] heartbeat send skipped"),
            },
            Step::Playback => {
                if audio.play_tick(&continuity.audio) && audio.wants_feedback() {
                    send_audio_feedback(
                        &transport,
                        &mut audio,
                        &continuity.audio,
                        last_rtt_us,
                        &continuity,
                    )
                    .await;
                }
            }
            Step::Send => {
                if let Some(send) = active.as_mut() {
                    match send.tick(&transport, &continuity, &event_tx).await {
                        SendOutcome::Continue => {}
                        SendOutcome::Done | SendOutcome::Failed => active = None,
                        SendOutcome::Requeue => {
                            if let Some(send) = active.take() {
                                continuity.requeue_transfer(send.into_pending());
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(send) = active.take() {
        continuity.requeue_transfer(send.into_pending());
    }
    continuity.clear_lan_metrics();
    let lost = {
        let mut machine = continuity.handoff.lock().unwrap_or_else(|e| e.into_inner());
        machine.lan_lost()
    };
    if let Some(transition) = lost {
        let payload = continuity.handoff_payload(&fingerprint, &transition);
        let _ = event_tx.send(LanEvent::Handoff(payload)).await;
    }
}

async fn resolve_addr(host: &str, port: u16) -> Result<SocketAddr, String> {
    let mut addrs = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| "LAN host lookup timed out".to_string())?
    .map_err(|e| format!("LAN host lookup failed: {e}"))?;
    addrs
        .next()
        .ok_or_else(|| "LAN host resolved to no address".to_string())
}

/// Generate the desktop-side QR pairing offer: the desktop identity key,
/// target LAN endpoint, a single-use 128-bit secret and absolute expiry.
/// The caller renders the returned URI as a QR code for the Android app.
#[tauri::command]
#[specta::specta]
pub async fn create_lan_pairing_qr(
    host: String,
    port: u16,
    ttl_ms: Option<u64>,
) -> Result<LanPairingQrPayload, String> {
    validate_lan_target(&host, port)?;
    let identity = tokio::task::spawn_blocking(|| {
        IdentityStore::new()
            .and_then(|store| store.load_or_generate())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("identity task failed: {e}"))??;
    let ttl_ms = ttl_ms.unwrap_or(QR_PAIRING_DEFAULT_TTL_MS);
    let offer = QrPairingOffer::generate(identity.public(), host.clone(), port, ttl_ms, now_ms())
        .map_err(|e| e.to_string())?;
    Ok(LanPairingQrPayload {
        uri: offer.encode_uri(),
        host,
        port,
        expires_at_ms: offer.expires_at_ms(),
    })
}

fn lan_error_slug(message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        "timeout"
    } else if lower.contains("pinned key") || lower.contains("peer key") {
        "peer_key_mismatch"
    } else if lower.contains("keychain")
        || lower.contains("identity")
        || lower.contains("pin lookup")
    {
        "keychain"
    } else if lower.contains("qr") || lower.contains("pairing") {
        "pairing_failed"
    } else {
        "lan_connect_failed"
    }
}

/// QR pairing: the Android device scans/pastes the desktop URI, bounds the
/// HMAC proof to both identities, and both sides pin the peer key.
#[tauri::command]
#[specta::specta]
pub async fn pair_lan_device_qr(
    uri: String,
    label: Option<String>,
    continuity: State<'_, Arc<ContinuityState>>,
    db_state: State<'_, Arc<DatabaseState>>,
    app: AppHandle,
) -> Result<LanPairingPayload, String> {
    let offer = match QrPairingOffer::parse_uri(&uri) {
        Ok(offer) => offer,
        Err(error) => {
            let message = error.to_string();
            continuity.record_error(lan_error_slug(&message));
            return Err(message);
        }
    };
    if offer.is_expired(now_ms()) {
        continuity.record_error("pairing_expired");
        return Err("pairing QR code has expired".into());
    }
    let host = offer.host().to_string();
    let port = offer.port();
    let result = pair_lan_device_inner(
        host,
        port,
        label,
        continuity.inner().clone(),
        db_state,
        app,
        Some(offer),
    )
    .await;
    if let Err(error) = &result {
        continuity.record_error(lan_error_slug(error));
    }
    result
}

/// Pair and connect to a LAN device over encrypted QUIC (PHASE_2 §1/§5).
/// Returns the 6-word SAS; a first pairing stays locked until
/// `verify_fingerprint` confirms it.
#[tauri::command]
#[specta::specta]
pub async fn pair_lan_device(
    host: String,
    port: u16,
    label: Option<String>,
    continuity: State<'_, Arc<ContinuityState>>,
    db_state: State<'_, Arc<DatabaseState>>,
    app: AppHandle,
) -> Result<LanPairingPayload, String> {
    let result = pair_lan_device_inner(
        host,
        port,
        label,
        continuity.inner().clone(),
        db_state,
        app,
        None,
    )
    .await;
    if let Err(error) = &result {
        continuity.record_error(lan_error_slug(error));
    }
    result
}

fn validate_lan_target(host: &str, port: u16) -> Result<(), String> {
    let probe = LanEndpoint {
        fingerprint_hex: "0000000000000000".into(),
        label: "probe".into(),
        platform: Platform::Android,
        capabilities: 0,
        host: host.to_string(),
        port,
    };
    probe.validate().map_err(|e| e.to_string())
}

pub(super) async fn saved_endpoint_permissions(
    db_state: &DatabaseState,
    endpoint: &LanEndpoint,
) -> u32 {
    let guard = db_state.db.lock().await;
    guard
        .as_ref()
        .and_then(|db| {
            db.get_paired_device_permissions(&endpoint.fingerprint_hex)
                .ok()
        })
        .unwrap_or(DEFAULT_DEVICE_PERMISSIONS)
}

/// Reconnect the most recent saved, pinned LAN endpoint as a standby leg
/// after USB loss. Only already-trusted endpoints are tried (a new pairing
/// always requires the SAS prompt); failures fall through to the next
/// endpoint. Returns the installed fingerprint.
pub(crate) async fn reconnect_saved_lan(
    continuity: &Arc<ContinuityState>,
    db_state: &Arc<DatabaseState>,
    app: &AppHandle,
) -> Result<String, String> {
    let saved = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.list_lan_endpoints().ok())
            .unwrap_or_default()
    };
    if saved.is_empty() {
        return Err("no saved LAN endpoint".into());
    }
    let identity = tokio::task::spawn_blocking(|| {
        IdentityStore::new()
            .and_then(|store| store.load_or_generate())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("identity task failed: {e}"))??;
    let mut last_error = "no trusted saved LAN endpoint".to_string();
    for endpoint in saved {
        let expected = {
            let probe = endpoint.clone();
            tokio::task::spawn_blocking(move || expected_peer(&KeychainPeerPins, &probe))
                .await
                .map_err(|e| format!("pin lookup task failed: {e}"))?
                .map_err(|e| e.to_string())?
        };
        let Some(expected) = expected else {
            continue;
        };
        let permissions = saved_endpoint_permissions(db_state, &endpoint).await;
        match connect_saved_endpoint(
            &identity,
            &endpoint,
            expected,
            continuity.lan_capabilities_for_permissions(permissions),
        )
        .await
        {
            Ok((mut transport, peer_key)) => {
                let fingerprint = discovery_fingerprint(&peer_key);
                let pairing = match PairingSession::begin(endpoint, identity.public(), peer_key) {
                    Ok(pairing) => pairing,
                    Err(error) => {
                        last_error = error.to_string();
                        continue;
                    }
                };
                if let Err(error) = transport.confirm_sas().await {
                    last_error = error.to_string();
                    continue;
                }
                let app_settings = {
                    let guard = db_state.db.lock().await;
                    guard
                        .as_ref()
                        .and_then(|db| db.get_app_settings().ok())
                        .unwrap_or_default()
                };
                let _ = continuity.audio().apply_settings(&app_settings);
                continuity.stop_lan().await;
                let (event_tx, event_rx) = mpsc::channel(EVENT_QUEUE);
                tokio::spawn(forward_events(event_rx, app.clone()));
                continuity
                    .install_lan_with_permissions(
                        transport,
                        pairing,
                        true,
                        fingerprint.clone(),
                        permissions,
                        event_tx,
                    )
                    .await;
                return Ok(fingerprint);
            }
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

pub(super) async fn connect_saved_endpoint(
    identity: &openmirror_core::crypto::keypair::KeyPair,
    endpoint: &LanEndpoint,
    expected_peer: [u8; 32],
    capabilities: u32,
) -> Result<(QuicTransport, openmirror_core::crypto::keypair::PublicKey), String> {
    let addr = resolve_addr(&endpoint.host, endpoint.port).await?;
    let config = QuicConfig {
        identity: identity.clone(),
        expected_peer: Some(expected_peer),
        capabilities,
        display_name: DISPLAY_NAME.to_string(),
        pairing: None,
    };
    let transport = tokio::time::timeout(FALLBACK_CONNECT_TIMEOUT, connect(addr, config))
        .await
        .map_err(|_| "LAN connection timed out".to_string())?
        .map_err(|e| e.to_string())?;
    let peer_key =
        openmirror_core::crypto::keypair::PublicKey::from_slice(&transport.peer_identity())
            .map_err(|e| e.to_string())?;
    if peer_key.0 != expected_peer {
        return Err("peer key does not match the pinned key".into());
    }
    Ok((transport, peer_key))
}

async fn pair_lan_device_inner(
    host: String,
    port: u16,
    label: Option<String>,
    continuity: Arc<ContinuityState>,
    db_state: State<'_, Arc<DatabaseState>>,
    app: AppHandle,
    qr_offer: Option<QrPairingOffer>,
) -> Result<LanPairingPayload, String> {
    validate_lan_target(&host, port)?;

    let saved = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.list_lan_endpoints().ok())
            .and_then(|list| list.into_iter().find(|e| e.host == host && e.port == port))
    };
    let expected = match saved.clone() {
        Some(endpoint) => Some(
            tokio::task::spawn_blocking(move || expected_peer(&KeychainPeerPins, &endpoint))
                .await
                .map_err(|e| format!("pin lookup task failed: {e}"))?
                .map_err(|e| e.to_string())?,
        ),
        None => None,
    };

    let identity = tokio::task::spawn_blocking(|| {
        IdentityStore::new()
            .and_then(|store| store.load_or_generate())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("identity task failed: {e}"))??;

    let using_qr = qr_offer.is_some();
    if let Some(offer) = &qr_offer {
        if offer.desktop_public() != identity.public() {
            return Err("pairing QR code was generated for a different desktop identity".into());
        }
        if offer.is_expired(now_ms()) {
            return Err("pairing QR code has expired".into());
        }
    }
    let pairing_mode = qr_offer
        .map(|offer| {
            QrPairingMode::new(offer, QR_PAIRING_MAX_FAILED_ATTEMPTS)
                .map(|mode| Arc::new(StdMutex::new(mode)))
        })
        .transpose()
        .map_err(|e| e.to_string())?;

    let connect_permissions = {
        let guard = db_state.db.lock().await;
        match saved.as_ref() {
            Some(endpoint) => guard
                .as_ref()
                .and_then(|db| {
                    db.get_paired_device_permissions(&endpoint.fingerprint_hex)
                        .ok()
                })
                .unwrap_or(DEFAULT_DEVICE_PERMISSIONS),
            None => DEFAULT_DEVICE_PERMISSIONS,
        }
    };
    let addr = resolve_addr(&host, port).await?;
    let config = QuicConfig {
        identity: identity.clone(),
        expected_peer: expected.flatten(),
        capabilities: continuity.lan_capabilities_for_permissions(connect_permissions),
        display_name: DISPLAY_NAME.to_string(),
        pairing: pairing_mode,
    };
    let mut transport = tokio::time::timeout(CONNECT_TIMEOUT, connect(addr, config))
        .await
        .map_err(|_| "LAN connection timed out".to_string())?
        .map_err(|e| e.to_string())?;

    let peer_key =
        openmirror_core::crypto::keypair::PublicKey::from_slice(&transport.peer_identity())
            .map_err(|e| e.to_string())?;
    let fingerprint = discovery_fingerprint(&peer_key);
    let pin_store = KeychainPeerPins::new();
    let pinned = {
        let fp = fingerprint.clone();
        tokio::task::spawn_blocking(move || pin_store.pinned_key(&fp))
            .await
            .map_err(|e| format!("pin lookup task failed: {e}"))?
            .map_err(|e| e.to_string())?
    };
    let mut trusted = match pinned {
        Some(pin) if pin != peer_key => {
            return Err("peer key does not match the pinned key".into());
        }
        Some(_) => true,
        None => false,
    };

    let label = label
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .or_else(|| saved.as_ref().map(|e| e.label.clone()))
        .unwrap_or_else(|| format!("LAN device {fingerprint}"));
    let platform = saved
        .as_ref()
        .map(|e| e.platform)
        .unwrap_or(Platform::Android);
    let target_host = host.clone();
    let endpoint = LanEndpoint {
        fingerprint_hex: fingerprint.clone(),
        label: label.clone(),
        platform,
        capabilities: transport.capabilities(),
        host,
        port,
    };
    let pairing =
        PairingSession::begin(endpoint, identity.public(), peer_key).map_err(|e| e.to_string())?;
    let sas = pairing.sas().to_string();

    if using_qr && !trusted {
        let pairing_for_pin = pairing.clone();
        tokio::task::spawn_blocking(move || pairing_for_pin.confirm(&KeychainPeerPins, true))
            .await
            .map_err(|e| format!("pairing task failed: {e}"))?
            .map_err(|e| e.to_string())?;
        trusted = true;
    }
    if trusted {
        transport.confirm_sas().await.map_err(|e| e.to_string())?;
    }

    let app_settings = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.get_app_settings().ok())
            .unwrap_or_default()
    };
    let _ = continuity.audio().apply_settings(&app_settings);

    let continuity_arc = continuity.clone();
    let permissions = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.get_paired_device_permissions(&fingerprint).ok())
            .unwrap_or(DEFAULT_DEVICE_PERMISSIONS)
    };
    continuity_arc.stop_lan().await;
    let (event_tx, event_rx) = mpsc::channel(EVENT_QUEUE);
    tokio::spawn(forward_events(event_rx, app));
    continuity_arc
        .install_lan_with_permissions(
            transport,
            pairing,
            trusted,
            fingerprint.clone(),
            permissions,
            event_tx.clone(),
        )
        .await;
    continuity_arc.set_lan_target(target_host, port, fingerprint.clone());
    continuity_arc.clear_last_error();

    if let Some(payload) = continuity.establish_lan(&fingerprint) {
        let _ = event_tx.send(LanEvent::Handoff(payload)).await;
    }

    let saved_video_prefs = {
        let guard = db_state.db.lock().await;
        if let Some(db) = guard.as_ref() {
            if trusted {
                if let Err(e) = db.upsert_paired_device(&fingerprint, &label, platform.as_str()) {
                    tracing::warn!("[db] failed to register paired device: {e}");
                }
            }
            if let Err(e) = db.close_all_open_sessions("replaced") {
                tracing::warn!("[db] failed to close previous session history: {e}");
            }
            if let Err(e) = db.record_session_start(&fingerprint, "lan") {
                tracing::warn!("[db] failed to record session history: {e}");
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
    if let Some(prefs) = saved_video_prefs {
        continuity_arc.set_lan_video_prefs(&fingerprint, prefs.clone());
        if trusted {
            if let Err(error) = continuity_arc
                .send_lan_video_settings(&fingerprint, prefs)
                .await
            {
                tracing::warn!(%error, "[lan] persisted video settings send failed");
            }
        }
    }

    Ok(LanPairingPayload {
        fingerprint,
        label,
        sas,
        trusted,
    })
}
