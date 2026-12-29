// Phase 2d (#66): desktop LAN continuity runtime and Tauri contract
// (PHASE_2 §2 handoff state machine, §5 commands/events).
//
// A single LAN session owns its `QuicTransport` inside one task that selects
// between incoming encrypted frames and commands from Tauri (single owner, no
// lock held across `recv`). Pairing goes through the OS keychain pins
// (`discovery::pairing`); a first pairing returns the 6-word SAS and keeps
// every data channel locked until `verify_fingerprint` confirms it. Clipboard
// text and notifications stay in RAM only — nothing here touches SQLite.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;

use openmirror_core::crypto::keystore::IdentityStore;
use openmirror_core::discovery::pairing::{
    expected_peer, KeychainPeerPins, PairingSession, PeerPinStore,
};
use openmirror_core::discovery::{discovery_fingerprint, LanEndpoint, Platform};
use openmirror_core::error::TransportError;
use openmirror_core::protocol::continuity::{
    validate_file_name, FileHashHeader, FileResume, FileTransferHeader, HandoffAck,
    HandoffTransport, Heartbeat, NotificationMessage, QuickReply, ABR_MAX_RTT_US,
    CAPABILITY_AUDIO, CAPABILITY_CLIPBOARD, CAPABILITY_FILE_TRANSFER, CAPABILITY_NOTIFICATIONS,
    FRAME_TYPE_AUDIO, FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH, FRAME_TYPE_FILE_RESUME,
    FRAME_TYPE_FILE_TRANSFER_HEADER, FRAME_TYPE_HANDOFF_ACK, FRAME_TYPE_HEARTBEAT,
    FRAME_TYPE_NOTIFICATION, STREAM_ID_AUDIO, STREAM_ID_CLIPBOARD, STREAM_ID_FILE_TRANSFER,
    STREAM_ID_HANDSHAKE, STREAM_ID_NOTIFICATIONS,
};
use openmirror_core::protocol::control::{
    clipboard_text_sha256_hex, parse_clipboard_event, validate_clipboard_text,
};
use openmirror_core::protocol::frame::FrameType;
use openmirror_core::transport::file_transfer::{
    verify_file_digest, FileTransferReceiver, FileTransferSender, TransferRate,
    DEFAULT_TRANSFER_RATE_MBPS,
};
use openmirror_core::transport::handoff::{HandoffMachine, HandoffTransition};
use openmirror_core::transport::quic::{connect, IncomingFrame, QuicConfig, QuicTransport};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio::time::{Instant, MissedTickBehavior};

use crate::audio::{AudioRuntime, AudioSession, AudioSink, CpalSink};

use super::DatabaseState;

pub const EVENT_TRANSPORT_HANDOFF: &str = "transport:handoff";
pub const EVENT_CLIPBOARD_REMOTE: &str = "clipboard:remote";
pub const EVENT_NOTIFICATION_RECEIVED: &str = "notification:received";
pub const EVENT_TRANSFER_UPDATE: &str = "transfer:update";

/// Channels the desktop LAN peer actually implements today (negotiated
/// intersection). Video/input stay off until their desktop runtime lands.
pub(crate) const DESKTOP_LAN_CAPABILITIES: u32 =
    CAPABILITY_CLIPBOARD | CAPABILITY_NOTIFICATIONS | CAPABILITY_FILE_TRANSFER | CAPABILITY_AUDIO;

const DISPLAY_NAME: &str = "OpenMirror Desktop";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
const COMMAND_QUEUE: usize = 16;
const EVENT_QUEUE: usize = 64;
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
const PLAYBACK_TICK: Duration = Duration::from_millis(20);
const PENDING_HEARTBEATS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TransportHandoffPayload {
    pub serial: String,
    /// Current (or last) carrier: `"usb"` or `"lan"`.
    pub transport: String,
    pub handoff: String,
    #[serde(rename = "rttMs", skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ClipboardRemotePayload {
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct NotificationReceivedPayload {
    pub id: u64,
    #[serde(rename = "appName")]
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp: u64,
    #[serde(rename = "supportsQuickReply")]
    pub supports_quick_reply: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TransferUpdatePayload {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub transferred: u64,
    /// `"transferring"`, `"completed"`, `"error"` or `"cancelled"`.
    pub status: String,
    pub error: Option<String>,
    pub path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct LanPairingPayload {
    pub fingerprint: String,
    pub label: String,
    /// 6-word SAS for first pairing; identical to `QuicTransport::sas`.
    pub sas: String,
    /// True when the peer key was already pinned (silent reconnect).
    pub trusted: bool,
}

/// Event waiting to be emitted by the forwarding task (keeps the runtime
/// testable without a Tauri `AppHandle`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LanEvent {
    Handoff(TransportHandoffPayload),
    Clipboard(ClipboardRemotePayload),
    Notification(NotificationReceivedPayload),
    Transfer(TransferUpdatePayload),
}

enum LanCommand {
    ConfirmSas(oneshot::Sender<Result<(), String>>),
    Clipboard {
        text: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    NotificationReply {
        id: u64,
        text: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    SendFile {
        ui_id: String,
        transfer_id: u64,
        file_name: String,
        data: Vec<u8>,
        sha256: [u8; 32],
        reply: oneshot::Sender<Result<(), String>>,
    },
    Stop,
}

struct LanHandle {
    cmd_tx: mpsc::Sender<LanCommand>,
    task: tokio::task::JoinHandle<()>,
    pairing: PairingSession,
    trusted: bool,
}

/// Managed continuity state: the active LAN leg plus the handoff machine.
pub struct ContinuityState {
    inner: Mutex<Option<LanHandle>>,
    handoff: StdMutex<HandoffMachine>,
    usb_serial: StdMutex<Option<String>>,
    last_clipboard_hash: StdMutex<Option<String>>,
    next_transfer_id: AtomicU64,
    cancelled_transfers: StdMutex<HashSet<String>>,
    incoming_files: StdMutex<HashMap<u64, FileTransferReceiver>>,
    transfer_dir: StdMutex<Option<PathBuf>>,
    audio: Arc<AudioRuntime>,
}

fn fresh_session_id() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    (nanos as u64) & (i64::MAX as u64)
}

fn transport_name(transport: HandoffTransport) -> &'static str {
    match transport {
        HandoffTransport::Usb => "usb",
        HandoffTransport::Lan => "lan",
    }
}

impl ContinuityState {
    pub fn new() -> Self {
        Self::with_audio_sink(Arc::new(CpalSink::new()))
    }

    /// Construct with an injected audio sink (hardware-free tests/loopback).
    pub fn with_audio_sink(sink: Arc<dyn AudioSink>) -> Self {
        Self {
            inner: Mutex::new(None),
            handoff: StdMutex::new(HandoffMachine::new(fresh_session_id())),
            usb_serial: StdMutex::new(None),
            last_clipboard_hash: StdMutex::new(None),
            next_transfer_id: AtomicU64::new(1),
            cancelled_transfers: StdMutex::new(HashSet::new()),
            incoming_files: StdMutex::new(HashMap::new()),
            transfer_dir: StdMutex::new(None),
            audio: Arc::new(AudioRuntime::new(sink)),
        }
    }

    pub fn audio(&self) -> &Arc<AudioRuntime> {
        &self.audio
    }

    /// Override the incoming file directory (tests); defaults to
    /// `~/Downloads/OpenMirror`.
    #[cfg(any(test, feature = "test-bridge"))]
    pub fn set_transfer_dir(&self, dir: PathBuf) {
        *self.transfer_dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    }

    fn incoming_dir(&self) -> PathBuf {
        if let Some(dir) = self
            .transfer_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return dir;
        }
        dirs::download_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("OpenMirror")
    }

    pub fn cancel_transfer(&self, id: &str) {
        self.cancelled_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string());
    }

    fn is_transfer_cancelled(&self, id: &str) -> bool {
        self.cancelled_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }

    fn handoff_payload(
        &self,
        serial_fallback: &str,
        t: &HandoffTransition,
    ) -> TransportHandoffPayload {
        let serial = self
            .usb_serial
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| serial_fallback.to_string());
        let carrier = t
            .transport()
            .or_else(|| t.from.transport())
            .expect("a transition always involves a transport");
        TransportHandoffPayload {
            serial,
            transport: transport_name(carrier).to_string(),
            handoff: t.to.as_str().to_string(),
            rtt_ms: None,
        }
    }

    /// USB session established: `idle → usb_active` or `lan_fallback →
    /// promoting_usb → usb_active` (USB preferred). Returns events to emit.
    pub fn usb_connected(&self, serial: &str) -> Vec<TransportHandoffPayload> {
        *self.usb_serial.lock().unwrap_or_else(|e| e.into_inner()) = Some(serial.to_string());
        let mut out = Vec::new();
        let mut machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = machine.usb_connected() {
            out.push(self.handoff_payload(serial, &t));
        }
        if machine.state() == openmirror_core::transport::handoff::HandoffState::PromotingUsb {
            // USB session came up right now; its keys are fresh, so the probe
            // is already confirmed.
            if let Some(t) = machine.promoted(true) {
                out.push(self.handoff_payload(serial, &t));
            }
        }
        out
    }

    /// USB session ended. Falls back to a live LAN leg when present.
    pub fn usb_lost(&self, serial: &str, lan_reachable: bool) -> Vec<TransportHandoffPayload> {
        let mut serial_guard = self.usb_serial.lock().unwrap_or_else(|e| e.into_inner());
        if serial_guard.as_deref() == Some(serial) {
            *serial_guard = None;
        }
        let mut out = Vec::new();
        let mut machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = machine.usb_lost(lan_reachable) {
            out.push(TransportHandoffPayload {
                serial: serial.to_string(),
                transport: transport_name(
                    t.transport()
                        .or_else(|| t.from.transport())
                        .unwrap_or(HandoffTransport::Lan),
                )
                .to_string(),
                handoff: t.to.as_str().to_string(),
                rtt_ms: None,
            });
        }
        out
    }

    fn note_outgoing_clipboard(&self, text: &str) {
        *self
            .last_clipboard_hash
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(clipboard_text_sha256_hex(text));
    }

    /// §4 echo-loop guard: drop an incoming payload whose text matches what we
    /// just sent (RAM-only hash, never persisted).
    fn accept_incoming_clipboard(&self, text: &str) -> bool {
        let hash = clipboard_text_sha256_hex(text);
        let mut last = self
            .last_clipboard_hash
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if last.as_deref() == Some(hash.as_str()) {
            return false;
        }
        *last = Some(hash);
        true
    }

    /// Confirm the SAS of a pending first pairing: pins the peer key in the
    /// OS keychain and unlocks the LAN data channels. No-op when no LAN
    /// session exists (USB-only `verify_fingerprint`).
    pub async fn confirm_sas(&self) -> Result<(), String> {
        let mut guard = self.inner.lock().await;
        let Some(handle) = guard.as_mut() else {
            return Ok(());
        };
        if !handle.trusted {
            let pairing = handle.pairing.clone();
            tokio::task::spawn_blocking(move || pairing.confirm(&KeychainPeerPins, true))
                .await
                .map_err(|e| format!("pairing task failed: {e}"))?
                .map_err(|e| e.to_string())?;
            handle.trusted = true;
        }
        let (tx, rx) = oneshot::channel();
        handle
            .cmd_tx
            .send(LanCommand::ConfirmSas(tx))
            .await
            .map_err(|_| "LAN session is not running".to_string())?;
        drop(guard);
        rx.await.map_err(|_| "LAN session closed".to_string())?
    }

    /// Mark the LAN leg as established when no USB session owns the mirror.
    pub(crate) fn establish_lan(&self, serial_fallback: &str) -> Option<TransportHandoffPayload> {
        let transition = {
            let mut machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
            machine.lan_established()
        }?;
        Some(self.handoff_payload(serial_fallback, &transition))
    }

    /// Install the single active LAN leg: spawns its runtime task and stores
    /// the command handle. The caller stops any previous leg first.
    pub(crate) async fn install_lan(
        self: &Arc<Self>,
        transport: QuicTransport,
        pairing: PairingSession,
        trusted: bool,
        fingerprint: String,
        event_tx: mpsc::Sender<LanEvent>,
    ) {
        let (cmd_tx, cmd_rx) = mpsc::channel(COMMAND_QUEUE);
        let task = tokio::spawn(run_lan_session(
            transport,
            fingerprint,
            cmd_rx,
            event_tx,
            self.clone(),
        ));
        *self.inner.lock().await = Some(LanHandle {
            cmd_tx,
            task,
            pairing,
            trusted,
        });
    }

    /// Stop the LAN leg (reject SAS, or replace on a new pairing).
    pub async fn stop_lan(&self) {
        let Some(handle) = self.inner.lock().await.take() else {
            return;
        };
        let _ = handle.cmd_tx.send(LanCommand::Stop).await;
        let _ = tokio::time::timeout(STOP_TIMEOUT, handle.task).await;
    }

    pub async fn send_clipboard(&self, text: String) -> Result<(), String> {
        validate_clipboard_text(&text).map_err(|e| e.to_string())?;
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
        if ui_id.is_empty() || ui_id.len() > 128 || ui_id.chars().any(char::is_control) {
            return Err("invalid transfer id".into());
        }
        let transfer_id = self.next_transfer_id.fetch_add(1, Ordering::Relaxed);
        let guard = self.inner.lock().await;
        let handle = guard
            .as_ref()
            .ok_or_else(|| "no active LAN session".to_string())?;
        let (tx, rx) = oneshot::channel();
        handle
            .cmd_tx
            .send(LanCommand::SendFile {
                ui_id,
                transfer_id,
                file_name,
                data,
                sha256,
                reply: tx,
            })
            .await
            .map_err(|_| "LAN session is not running".to_string())?;
        drop(guard);
        rx.await.map_err(|_| "LAN session closed".to_string())?
    }

    pub async fn send_notification_reply(&self, id: u64, text: String) -> Result<(), String> {
        let quick_reply = QuickReply {
            notification_id: id,
            text: text.clone(),
        };
        quick_reply.validate().map_err(|e| e.to_string())?;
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

impl Default for ContinuityState {
    fn default() -> Self {
        Self::new()
    }
}

/// Validate the UI's `{ text, sha256 }` pair before shipping clipboard over
/// LAN: the digest must be the real SHA-256 of the UTF-8 text.
pub fn validate_clipboard_sync(text: &str, sha256: &str) -> Result<(), String> {
    validate_clipboard_text(text).map_err(|e| e.to_string())?;
    let digest = sha256.trim().to_ascii_lowercase();
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("sha256 must be 64 hex characters".into());
    }
    if digest != clipboard_text_sha256_hex(text) {
        return Err("sha256 does not match the clipboard text".into());
    }
    Ok(())
}

/// Decode one incoming LAN frame into a UI event (or `None` when the frame is
/// not a client-facing channel or fails validation; fail closed).
pub fn dispatch_incoming(
    frame: IncomingFrame,
    handoff: &StdMutex<HandoffMachine>,
    serial_fallback: &str,
    continuity: &ContinuityState,
) -> Option<LanEvent> {
    match (frame.stream_id, frame.frame_type) {
        (STREAM_ID_CLIPBOARD, kind) if kind == FrameType::ControlEvent as u32 => {
            let text = parse_clipboard_event(&frame.payload).ok()?;
            if !continuity.accept_incoming_clipboard(&text) {
                return None;
            }
            Some(LanEvent::Clipboard(ClipboardRemotePayload { text }))
        }
        (STREAM_ID_NOTIFICATIONS, FRAME_TYPE_NOTIFICATION) => {
            let notification = NotificationMessage::decode(&frame.payload).ok()?;
            Some(LanEvent::Notification(NotificationReceivedPayload {
                id: notification.id,
                app_name: notification.app_name,
                title: notification.title,
                body: notification.body,
                timestamp: notification.timestamp_ms,
                supports_quick_reply: notification.supports_quick_reply,
            }))
        }
        (STREAM_ID_HANDSHAKE, FRAME_TYPE_HANDOFF_ACK) => {
            let ack = HandoffAck::decode(&frame.payload).ok()?;
            let transition = {
                let mut machine = handoff.lock().unwrap_or_else(|e| e.into_inner());
                match machine.apply_ack(&ack) {
                    Ok(transition) => transition,
                    Err(error) => {
                        tracing::warn!(%error, "[lan] rejected handoff ack");
                        None
                    }
                }
            }?;
            Some(LanEvent::Handoff(
                continuity.handoff_payload(serial_fallback, &transition),
            ))
        }
        _ => None,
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
        }
    }
}

async fn emit_transfer(event_tx: &mpsc::Sender<LanEvent>, payload: TransferUpdatePayload) {
    let _ = event_tx.send(LanEvent::Transfer(payload)).await;
}

struct OutgoingFile {
    ui_id: String,
    transfer_id: u64,
    file_name: String,
    data: Vec<u8>,
    sha256: [u8; 32],
}

/// Wait for the receiver's `FileResume` acknowledgement after the header.
/// Other frames that arrive meanwhile keep flowing through the normal runtime
/// handlers. `shortcut: a peer that never sends FileResume falls back to
/// offset 0 after 5s; upgrade once every peer acks the header.`
async fn wait_for_file_resume(
    transport: &mut QuicTransport,
    transfer_id: u64,
    total_size: u64,
    ui_id: &str,
    file_name: &str,
    fingerprint: &str,
    continuity: &ContinuityState,
    event_tx: &mpsc::Sender<LanEvent>,
) -> Result<u64, String> {
    const RESUME_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
    let deadline = Instant::now() + RESUME_WAIT_TIMEOUT;
    loop {
        if continuity.is_transfer_cancelled(ui_id) {
            emit_transfer(
                event_tx,
                TransferUpdatePayload {
                    id: ui_id.to_string(),
                    name: file_name.to_string(),
                    size: total_size,
                    transferred: 0,
                    status: "cancelled".into(),
                    error: None,
                    path: None,
                },
            )
            .await;
            return Err("transfer cancelled".into());
        }
        if Instant::now() >= deadline {
            tracing::warn!(
                transfer_id,
                "[lan] peer never sent FileResume; starting at offset 0"
            );
            return Ok(0);
        }
        let frame = tokio::select! {
            frame = transport.recv() => match frame {
                Ok(frame) => frame,
                Err(error) => {
                    let message = error.to_string();
                    emit_transfer(
                        event_tx,
                        TransferUpdatePayload {
                            id: ui_id.to_string(),
                            name: file_name.to_string(),
                            size: total_size,
                            transferred: 0,
                            status: "error".into(),
                            error: Some(message.clone()),
                            path: None,
                        },
                    )
                    .await;
                    return Err(message);
                }
            },
            _ = tokio::time::sleep(Duration::from_millis(100)) => continue,
        };
        if frame.stream_id == STREAM_ID_FILE_TRANSFER {
            if frame.frame_type == FRAME_TYPE_FILE_RESUME {
                let Ok(resume) = FileResume::decode(&frame.payload) else {
                    continue;
                };
                if resume.transfer_id != transfer_id {
                    continue;
                }
                if resume.next_offset > total_size {
                    let message = "peer resume offset exceeds file size".to_string();
                    emit_transfer(
                        event_tx,
                        TransferUpdatePayload {
                            id: ui_id.to_string(),
                            name: file_name.to_string(),
                            size: total_size,
                            transferred: 0,
                            status: "error".into(),
                            error: Some(message.clone()),
                            path: None,
                        },
                    )
                    .await;
                    return Err(message);
                }
                return Ok(resume.next_offset);
            }
            handle_incoming_file_frame(transport, frame, continuity, event_tx).await;
        } else if frame.stream_id == STREAM_ID_HANDSHAKE && frame.frame_type == FRAME_TYPE_HEARTBEAT {
            continue;
        } else if let Some(event) =
            dispatch_incoming(frame, &continuity.handoff, fingerprint, continuity)
        {
            let _ = event_tx.send(event).await;
        }
    }
}

async fn send_file_frames(
    transport: &mut QuicTransport,
    file: OutgoingFile,
    fingerprint: &str,
    continuity: &ContinuityState,
    event_tx: &mpsc::Sender<LanEvent>,
) -> Result<(), String> {
    let OutgoingFile {
        ui_id,
        transfer_id,
        file_name,
        data,
        sha256,
    } = file;
    let sender = FileTransferSender::new(transfer_id, file_name.as_str(), data, None, Some(sha256))
        .map_err(|e| e.to_string())?;
    let header = sender.header(0).map_err(|e| e.to_string())?;
    let size = sender.total_size();
    if continuity.is_transfer_cancelled(ui_id.as_str()) {
        emit_transfer(
            event_tx,
            TransferUpdatePayload {
                id: ui_id.clone(),
                name: file_name.clone(),
                size,
                transferred: 0,
                status: "cancelled".into(),
                error: None,
                path: None,
            },
        )
        .await;
        return Err("transfer cancelled".into());
    }
    transport
        .send_file_header(&header)
        .await
        .map_err(|e| e.to_string())?;
    let mut offset = wait_for_file_resume(
        transport,
        transfer_id,
        size,
        ui_id.as_str(),
        file_name.as_str(),
        fingerprint,
        continuity,
        event_tx,
    )
    .await?;
    let rate = TransferRate::from_mbps(DEFAULT_TRANSFER_RATE_MBPS);
    emit_transfer(
        event_tx,
        TransferUpdatePayload {
            id: ui_id.clone(),
            name: file_name.clone(),
            size,
            transferred: offset,
            status: "transferring".into(),
            error: None,
            path: None,
        },
    )
    .await;
    while let Some(chunk) = sender.chunk_at(offset) {
        if continuity.is_transfer_cancelled(ui_id.as_str()) {
            emit_transfer(
                event_tx,
                TransferUpdatePayload {
                    id: ui_id,
                    name: file_name,
                    size,
                    transferred: offset,
                    status: "cancelled".into(),
                    error: None,
                    path: None,
                },
            )
            .await;
            return Err("transfer cancelled".into());
        }
        transport
            .send_file_chunk(&chunk)
            .await
            .map_err(|e| e.to_string())?;
        offset += chunk.data.len() as u64;
        emit_transfer(
            event_tx,
            TransferUpdatePayload {
                id: ui_id.clone(),
                name: file_name.clone(),
                size,
                transferred: offset,
                status: "transferring".into(),
                error: None,
                path: None,
            },
        )
        .await;
        let delay = rate.delay_for(chunk.data.len());
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
    }
    if continuity.is_transfer_cancelled(ui_id.as_str()) {
        emit_transfer(
            event_tx,
            TransferUpdatePayload {
                id: ui_id,
                name: file_name,
                size,
                transferred: offset,
                status: "cancelled".into(),
                error: None,
                path: None,
            },
        )
        .await;
        return Err("transfer cancelled".into());
    }
    let hash = sender
        .hash_at(offset)
        .ok_or_else(|| "file hash offset out of range".to_string())?;
    transport
        .send_file_hash(&hash)
        .await
        .map_err(|e| e.to_string())?;
    emit_transfer(
        event_tx,
        TransferUpdatePayload {
            id: ui_id,
            name: file_name,
            size,
            transferred: offset,
            status: "completed".into(),
            error: None,
            path: None,
        },
    )
    .await;
    Ok(())
}

async fn handle_incoming_file_frame(
    transport: &mut QuicTransport,
    frame: IncomingFrame,
    continuity: &ContinuityState,
    event_tx: &mpsc::Sender<LanEvent>,
) {
    match frame.frame_type {
        FRAME_TYPE_FILE_TRANSFER_HEADER => {
            let Ok(header) = FileTransferHeader::decode(&frame.payload) else {
                return;
            };
            let ui_id = format!("recv-{}", header.transfer_id);
            let already = continuity
                .incoming_files
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&header.transfer_id);
            if already {
                return;
            }
            let dir = continuity.incoming_dir();
            let receiver = match FileTransferReceiver::start(&header, &dir) {
                Ok(receiver) => receiver,
                Err(error) => {
                    emit_transfer(
                        event_tx,
                        TransferUpdatePayload {
                            id: ui_id,
                            name: header.file_name,
                            size: header.total_size,
                            transferred: 0,
                            status: "error".into(),
                            error: Some(error.to_string()),
                            path: None,
                        },
                    )
                    .await;
                    return;
                }
            };
            let resume = receiver.resume_message();
            let received = receiver.received();
            let name = header.file_name.clone();
            let total = header.total_size;
            continuity
                .incoming_files
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(header.transfer_id, receiver);
            emit_transfer(
                event_tx,
                TransferUpdatePayload {
                    id: ui_id,
                    name,
                    size: total,
                    transferred: received,
                    status: "transferring".into(),
                    error: None,
                    path: None,
                },
            )
            .await;
            let _ = transport.send_file_resume(&resume).await;
        }
        FRAME_TYPE_FILE_CHUNK => {
            let Ok(chunk) =
                openmirror_core::protocol::continuity::FileChunk::decode(&frame.payload)
            else {
                return;
            };
            let ui_id = format!("recv-{}", chunk.transfer_id);
            let update = {
                let mut files = continuity
                    .incoming_files
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let result = files
                    .get_mut(&chunk.transfer_id)
                    .map(|receiver| receiver.on_chunk(&chunk));
                match result {
                    Some(Ok(())) => files.get(&chunk.transfer_id).map(|receiver| {
                        TransferUpdatePayload {
                            id: ui_id,
                            name: receiver.file_name().to_string(),
                            size: receiver.total_size(),
                            transferred: receiver.received(),
                            status: "transferring".into(),
                            error: None,
                            path: None,
                        }
                    }),
                    Some(Err(error)) => {
                        let message = error.to_string();
                        files.remove(&chunk.transfer_id).map(|receiver| {
                            let payload = TransferUpdatePayload {
                                id: ui_id,
                                name: receiver.file_name().to_string(),
                                size: receiver.total_size(),
                                transferred: receiver.received(),
                                status: "error".into(),
                                error: Some(message),
                                path: None,
                            };
                            receiver.abort();
                            payload
                        })
                    }
                    None => None,
                }
            };
            if let Some(update) = update {
                emit_transfer(event_tx, update).await;
            }
        }
        FRAME_TYPE_FILE_HASH => {
            let Ok(hash) = FileHashHeader::decode(&frame.payload) else {
                return;
            };
            let ui_id = format!("recv-{}", hash.transfer_id);
            let outcome = {
                let mut files = continuity
                    .incoming_files
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let hash_matches = files
                    .get(&hash.transfer_id)
                    .map(|receiver| receiver.on_hash(&hash));
                match hash_matches {
                    Some(true) => {
                        let complete = files
                            .get(&hash.transfer_id)
                            .is_some_and(FileTransferReceiver::is_complete);
                        if complete {
                            files.remove(&hash.transfer_id).map(|receiver| {
                                let name = receiver.file_name().to_string();
                                let size = receiver.total_size();
                                match receiver.finish() {
                                    Ok(path) => TransferUpdatePayload {
                                        id: ui_id,
                                        name,
                                        size,
                                        transferred: size,
                                        status: "completed".into(),
                                        error: None,
                                        path: Some(path.to_string_lossy().into_owned()),
                                    },
                                    Err(error) => TransferUpdatePayload {
                                        id: ui_id,
                                        name,
                                        size,
                                        transferred: size,
                                        status: "error".into(),
                                        error: Some(error.to_string()),
                                        path: None,
                                    },
                                }
                            })
                        } else {
                            None
                        }
                    }
                    Some(false) => files.remove(&hash.transfer_id).map(|receiver| {
                        let payload = TransferUpdatePayload {
                            id: ui_id,
                            name: receiver.file_name().to_string(),
                            size: receiver.total_size(),
                            transferred: receiver.received(),
                            status: "error".into(),
                            error: Some("file hash verification failed".into()),
                            path: None,
                        };
                        receiver.abort();
                        payload
                    }),
                    None => None,
                }
            };
            if let Some(update) = outcome {
                let completed = update.status == "completed";
                emit_transfer(event_tx, update).await;
                if completed {
                    let _ = transport.send_file_hash(&hash).await;
                }
            }
        }
        _ => {}
    }
}

enum Step {
    Frame(Result<IncomingFrame, TransportError>),
    Command(Option<LanCommand>),
    Heartbeat,
    Playback,
}

async fn send_audio_feedback(
    transport: &QuicTransport,
    audio: &mut AudioSession,
    runtime: &AudioRuntime,
    rtt_us: u32,
) {
    let feedback = audio.feedback(runtime, rtt_us);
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
    let mut pending_heartbeats: VecDeque<(u64, Instant)> = VecDeque::new();
    let mut last_rtt_us: u32 = 0;

    loop {
        let step = tokio::select! {
            frame = transport.recv() => Step::Frame(frame),
            command = cmd_rx.recv() => Step::Command(command),
            _ = heartbeat_tick.tick() => Step::Heartbeat,
            _ = playback_tick.tick() => Step::Playback,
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
                    audio.accept_frame(&frame.payload, &continuity.audio);
                    if audio.wants_feedback() {
                        send_audio_feedback(&transport, &mut audio, &continuity.audio, last_rtt_us)
                            .await;
                    }
                } else if frame.stream_id == STREAM_ID_FILE_TRANSFER {
                    handle_incoming_file_frame(&mut transport, frame, &continuity, &event_tx).await;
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
            Step::Command(Some(LanCommand::SendFile {
                ui_id,
                transfer_id,
                file_name,
                data,
                sha256,
                reply,
            })) => {
                let result = send_file_frames(
                    &mut transport,
                    OutgoingFile {
                        ui_id,
                        transfer_id,
                        file_name,
                        data,
                        sha256,
                    },
                    &fingerprint,
                    &continuity,
                    &event_tx,
                )
                .await;
                let _ = reply.send(result);
            }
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
                    send_audio_feedback(&transport, &mut audio, &continuity.audio, last_rtt_us)
                        .await;
                }
            }
        }
    }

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
    let probe = LanEndpoint {
        fingerprint_hex: "0000000000000000".into(),
        label: "probe".into(),
        platform: Platform::Android,
        capabilities: 0,
        host: host.clone(),
        port,
    };
    probe.validate().map_err(|e| e.to_string())?;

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

    let addr = resolve_addr(&host, port).await?;
    let config = QuicConfig {
        identity: identity.clone(),
        expected_peer: expected.flatten(),
        capabilities: DESKTOP_LAN_CAPABILITIES,
        display_name: DISPLAY_NAME.to_string(),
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
    let trusted = match pinned {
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
    let endpoint = LanEndpoint {
        fingerprint_hex: fingerprint.clone(),
        label: label.clone(),
        platform: saved
            .as_ref()
            .map(|e| e.platform)
            .unwrap_or(Platform::Android),
        capabilities: transport.capabilities(),
        host,
        port,
    };
    let pairing =
        PairingSession::begin(endpoint, identity.public(), peer_key).map_err(|e| e.to_string())?;
    let sas = pairing.sas().to_string();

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
    continuity.audio().apply_settings(&app_settings);

    let continuity_arc = continuity.inner().clone();
    continuity_arc.stop_lan().await;
    let (event_tx, event_rx) = mpsc::channel(EVENT_QUEUE);
    tokio::spawn(forward_events(event_rx, app));
    continuity_arc
        .install_lan(
            transport,
            pairing,
            trusted,
            fingerprint.clone(),
            event_tx.clone(),
        )
        .await;

    if let Some(payload) = continuity.establish_lan(&fingerprint) {
        let _ = event_tx.send(LanEvent::Handoff(payload)).await;
    }

    Ok(LanPairingPayload {
        fingerprint,
        label,
        sas,
        trusted,
    })
}

/// Send UTF-8 clipboard text to the paired device over the encrypted LAN
/// clipboard channel. The caller supplies the SHA-256 echo-loop digest.
#[tauri::command]
#[specta::specta]
pub async fn sync_clipboard(
    text: String,
    sha256: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    validate_clipboard_sync(&text, &sha256)?;
    continuity.inner().send_clipboard(text).await
}

/// Send a quick reply for a mirrored notification over the encrypted LAN
/// notifications channel.
#[tauri::command]
#[specta::specta]
pub async fn send_notification_reply(
    id: u64,
    text: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    continuity.inner().send_notification_reply(id, text).await
}

/// Stream one drag-and-dropped file to the paired device over the encrypted
/// LAN file channel. The caller supplies the SHA-256 of the bytes; mismatches
/// are rejected before any frame is sent.
#[tauri::command]
#[specta::specta]
pub async fn send_file(
    transfer_id: String,
    file_name: String,
    data_base64: String,
    sha256: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(data_base64.as_bytes())
        .map_err(|_| "file data is not valid base64".to_string())?;
    validate_file_name(&file_name).map_err(|e| e.to_string())?;
    let digest = verify_file_digest(&data, &sha256)?;
    continuity
        .inner()
        .send_file(transfer_id, file_name, data, digest)
        .await
}

/// Cancel an in-flight outgoing file transfer between chunks.
#[tauri::command]
#[specta::specta]
pub fn cancel_file_transfer(
    transfer_id: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    if transfer_id.is_empty() || transfer_id.len() > 128 {
        return Err("invalid transfer id".into());
    }
    continuity.inner().cancel_transfer(&transfer_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmirror_core::crypto::keypair::KeyPair;
    use openmirror_core::protocol::continuity::{
        AbrFeedback, AudioFrame, CapabilityNegotiation, FileChunk, FileHashHeader, FileResume,
        FileTransferHeader, FRAME_TYPE_ABR_FEEDBACK, FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH,
        FRAME_TYPE_FILE_RESUME, FRAME_TYPE_FILE_TRANSFER_HEADER, FRAME_TYPE_HANDOFF_ACK,
        PROTOCOL_VERSION,
    };
    use openmirror_core::protocol::control::ControlEvent;
    use openmirror_core::transport::file_transfer::{file_sha256, FileTransferSender};
    use openmirror_core::transport::quic::QuicServer;
    use openmirror_core::transport::Transport;

    fn handoff_machine_promoting() -> StdMutex<HandoffMachine> {
        let mut machine = HandoffMachine::new(42);
        machine.lan_established();
        machine.usb_connected();
        StdMutex::new(machine)
    }

    #[test]
    fn event_names_match_the_ui_contract() {
        assert_eq!(EVENT_TRANSPORT_HANDOFF, "transport:handoff");
        assert_eq!(EVENT_CLIPBOARD_REMOTE, "clipboard:remote");
        assert_eq!(EVENT_NOTIFICATION_RECEIVED, "notification:received");
        assert_eq!(EVENT_TRANSFER_UPDATE, "transfer:update");
    }

    #[test]
    fn handoff_payload_serializes_to_the_contract_shape() {
        let payload = TransportHandoffPayload {
            serial: "MOCKUSB1".into(),
            transport: "lan".into(),
            handoff: "lan_fallback".into(),
            rtt_ms: None,
        };
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "serial": "MOCKUSB1",
                "transport": "lan",
                "handoff": "lan_fallback"
            })
        );
        let with_rtt = TransportHandoffPayload {
            rtt_ms: Some(12),
            ..payload
        };
        assert_eq!(
            serde_json::to_value(with_rtt).unwrap()["rttMs"],
            serde_json::json!(12)
        );
    }

    #[test]
    fn notification_and_clipboard_payloads_match_the_contract_shape() {
        let notification = NotificationReceivedPayload {
            id: 7,
            app_name: "Messages".into(),
            title: "Ann".into(),
            body: "hi".into(),
            timestamp: 1_700_000_000_000,
            supports_quick_reply: true,
        };
        assert_eq!(
            serde_json::to_value(&notification).unwrap(),
            serde_json::json!({
                "id": 7,
                "appName": "Messages",
                "title": "Ann",
                "body": "hi",
                "timestamp": 1_700_000_000_000u64,
                "supportsQuickReply": true
            })
        );
        let clipboard = ClipboardRemotePayload {
            text: "hello".into(),
        };
        assert_eq!(
            serde_json::to_value(&clipboard).unwrap(),
            serde_json::json!({ "text": "hello" })
        );
    }

    #[test]
    fn clipboard_sync_requires_a_matching_sha256() {
        let text = "hello";
        let digest = clipboard_text_sha256_hex(text);
        assert!(validate_clipboard_sync(text, &digest).is_ok());
        assert!(validate_clipboard_sync(text, &digest.to_uppercase()).is_ok());
        assert!(validate_clipboard_sync("other", &digest).is_err());
        assert!(validate_clipboard_sync(text, "not-hex").is_err());
        assert!(validate_clipboard_sync("", &clipboard_text_sha256_hex("")).is_err());
    }

    #[test]
    fn dispatch_decodes_remote_clipboard_and_drops_malformed_frames() {
        let continuity = ContinuityState::new();
        let handoff = StdMutex::new(HandoffMachine::new(1));
        let event = ControlEvent::Clipboard(openmirror_core::protocol::control::ClipboardEvent {
            text: "clip".into(),
        });
        let payload = bincode::serialize(&event).unwrap();
        let frame = IncomingFrame {
            stream_id: STREAM_ID_CLIPBOARD,
            frame_type: FrameType::ControlEvent as u32,
            seq: 0,
            payload: payload.clone(),
        };
        let dispatched = dispatch_incoming(frame, &handoff, "fp", &continuity).expect("clipboard");
        assert_eq!(
            dispatched,
            LanEvent::Clipboard(ClipboardRemotePayload {
                text: "clip".into()
            })
        );

        // Wrong channel: dropped.
        let wrong_channel = IncomingFrame {
            stream_id: STREAM_ID_HANDSHAKE,
            frame_type: FrameType::ControlEvent as u32,
            seq: 0,
            payload,
        };
        assert_eq!(
            dispatch_incoming(wrong_channel, &handoff, "fp", &continuity),
            None
        );

        // Truncated / garbage payload: fail closed.
        let garbage = IncomingFrame {
            stream_id: STREAM_ID_CLIPBOARD,
            frame_type: FrameType::ControlEvent as u32,
            seq: 0,
            payload: vec![1, 2, 3],
        };
        assert_eq!(
            dispatch_incoming(garbage, &handoff, "fp", &continuity),
            None
        );
    }

    #[test]
    fn echo_loop_guard_drops_the_desktops_own_clipboard_payload() {
        let continuity = ContinuityState::new();
        let handoff = StdMutex::new(HandoffMachine::new(1));
        continuity.note_outgoing_clipboard("echo");
        let event = ControlEvent::Clipboard(openmirror_core::protocol::control::ClipboardEvent {
            text: "echo".into(),
        });
        let frame = IncomingFrame {
            stream_id: STREAM_ID_CLIPBOARD,
            frame_type: FrameType::ControlEvent as u32,
            seq: 0,
            payload: bincode::serialize(&event).unwrap(),
        };
        assert_eq!(dispatch_incoming(frame, &handoff, "fp", &continuity), None);
    }

    #[test]
    fn dispatch_decodes_notifications_and_drops_invalid_ones() {
        let continuity = ContinuityState::new();
        let handoff = StdMutex::new(HandoffMachine::new(1));
        let notification = NotificationMessage {
            id: 9,
            app_name: "Messages".into(),
            title: "T".into(),
            body: "B".into(),
            timestamp_ms: 123,
            supports_quick_reply: true,
            icon: None,
        };
        let frame = IncomingFrame {
            stream_id: STREAM_ID_NOTIFICATIONS,
            frame_type: FRAME_TYPE_NOTIFICATION,
            seq: 0,
            payload: notification.encode().unwrap(),
        };
        let event = dispatch_incoming(frame, &handoff, "fp", &continuity).expect("notification");
        assert_eq!(
            event,
            LanEvent::Notification(NotificationReceivedPayload {
                id: 9,
                app_name: "Messages".into(),
                title: "T".into(),
                body: "B".into(),
                timestamp: 123,
                supports_quick_reply: true,
            })
        );

        let malformed = IncomingFrame {
            stream_id: STREAM_ID_NOTIFICATIONS,
            frame_type: FRAME_TYPE_NOTIFICATION,
            seq: 0,
            payload: vec![0u8; 3],
        };
        assert_eq!(
            dispatch_incoming(malformed, &handoff, "fp", &continuity),
            None
        );
    }

    #[test]
    fn handoff_ack_only_switches_transports_for_the_active_session() {
        let continuity = ContinuityState::new();
        let handoff = handoff_machine_promoting();
        let ack = HandoffAck {
            session_id: 42,
            transport: HandoffTransport::Usb,
            accepted: true,
        };
        let frame = IncomingFrame {
            stream_id: STREAM_ID_HANDSHAKE,
            frame_type: FRAME_TYPE_HANDOFF_ACK,
            seq: 0,
            payload: ack.encode().unwrap(),
        };
        let event = dispatch_incoming(frame, &handoff, "fp", &continuity).expect("handoff event");
        assert_eq!(
            event,
            LanEvent::Handoff(TransportHandoffPayload {
                serial: "fp".into(),
                transport: "usb".into(),
                handoff: "usb_active".into(),
                rtt_ms: None,
            })
        );
        assert_eq!(
            handoff.lock().unwrap().state(),
            openmirror_core::transport::handoff::HandoffState::UsbActive
        );
    }

    #[test]
    fn stale_handoff_ack_is_rejected_and_keeps_state() {
        let continuity = ContinuityState::new();
        let handoff = handoff_machine_promoting();
        let ack = HandoffAck {
            session_id: 43,
            transport: HandoffTransport::Usb,
            accepted: true,
        };
        let frame = IncomingFrame {
            stream_id: STREAM_ID_HANDSHAKE,
            frame_type: FRAME_TYPE_HANDOFF_ACK,
            seq: 0,
            payload: ack.encode().unwrap(),
        };
        assert_eq!(dispatch_incoming(frame, &handoff, "fp", &continuity), None);
        assert_eq!(
            handoff.lock().unwrap().state(),
            openmirror_core::transport::handoff::HandoffState::PromotingUsb
        );
    }

    #[test]
    fn usb_events_preserve_session_and_rekey() {
        let continuity = ContinuityState::new();
        let up = continuity.usb_connected("MOCKUSB1");
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].handoff, "usb_active");
        assert_eq!(up[0].transport, "usb");
        assert_eq!(up[0].serial, "MOCKUSB1");

        let down = continuity.usb_lost("MOCKUSB1", false);
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].handoff, "idle");
        let session = continuity.handoff.lock().unwrap().session_id();
        let epoch = continuity.handoff.lock().unwrap().key_epoch();
        assert_eq!(epoch, 1);

        let again = continuity.usb_connected("MOCKUSB1");
        assert_eq!(again[0].handoff, "usb_active");
        let machine = continuity.handoff.lock().unwrap();
        assert_eq!(machine.session_id(), session);
        assert_eq!(machine.key_epoch(), epoch + 1);
    }

    #[tokio::test]
    async fn no_lan_session_rejects_clipboard_and_notification_reply() {
        let continuity = ContinuityState::new();
        assert!(continuity.send_clipboard("hi".into()).await.is_err());
        assert!(continuity
            .send_notification_reply(1, "ok".into())
            .await
            .is_err());
        assert!(continuity.confirm_sas().await.is_ok());
    }

    #[tokio::test]
    async fn send_file_rejects_missing_session_and_bad_id() {
        let continuity = ContinuityState::new();
        let digest = file_sha256(b"hi");
        assert!(continuity
            .send_file("ui-1".into(), "a.txt".into(), b"hi".to_vec(), digest)
            .await
            .is_err());
        assert!(continuity
            .send_file(String::new(), "a.txt".into(), b"hi".to_vec(), digest)
            .await
            .is_err());
        assert!(continuity
            .send_file("ui-1".into(), "../evil".into(), b"hi".to_vec(), digest)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn notification_reply_rejects_empty_text_before_any_transport() {
        let continuity = ContinuityState::new();
        assert!(continuity
            .send_notification_reply(1, String::new())
            .await
            .is_err());
    }

    struct Device {
        transport: QuicTransport,
        sas: String,
    }

    async fn loopback() -> (QuicTransport, Device) {
        let device_identity = KeyPair::generate();
        let client_identity = KeyPair::generate();
        let mut device_config = QuicConfig::new(device_identity.clone(), "phone");
        device_config.expected_peer = Some(client_identity.public().0);
        let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
        let addr = server.local_addr().unwrap();
        let mut client_config = QuicConfig::new(client_identity, "desktop");
        client_config.expected_peer = Some(device_identity.public().0);
        client_config.capabilities = DESKTOP_LAN_CAPABILITIES;
        let accept = tokio::spawn(async move { server.accept().await });
        let client = tokio::time::timeout(Duration::from_secs(5), connect(addr, client_config))
            .await
            .expect("connect timeout")
            .expect("connect");
        let device = tokio::time::timeout(Duration::from_secs(5), accept)
            .await
            .expect("accept timeout")
            .expect("accept task")
            .expect("device accept");
        let sas = device.sas().to_string();
        (
            client,
            Device {
                transport: device,
                sas,
            },
        )
    }

    async fn next_data_frame(transport: &mut QuicTransport) -> IncomingFrame {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), transport.recv())
                .await
                .expect("recv timeout")
                .expect("recv");
            if frame.stream_id == STREAM_ID_HANDSHAKE && frame.frame_type == FRAME_TYPE_HEARTBEAT {
                continue;
            }
            return frame;
        }
    }

    fn pair_session_for(transport: &QuicTransport) -> PairingSession {
        let local = KeyPair::generate();
        let peer =
            openmirror_core::crypto::keypair::PublicKey::from_slice(&transport.peer_identity())
                .unwrap();
        PairingSession::begin(
            LanEndpoint {
                fingerprint_hex: "0011223344556677".into(),
                label: "phone".into(),
                platform: Platform::Android,
                capabilities: DESKTOP_LAN_CAPABILITIES,
                host: "127.0.0.1".into(),
                port: 7200,
            },
            local.public(),
            peer,
        )
        .unwrap()
    }

    fn pair_session(client: &QuicTransport) -> PairingSession {
        pair_session_for(client)
    }

    #[tokio::test]
    async fn loopback_clipboard_and_notifications_flow_through_the_runtime() {
        let (client, mut device) = loopback().await;
        assert_eq!(client.sas(), device.sas);
        let pairing = pair_session(&client);
        let continuity = Arc::new(ContinuityState::new());
        let (event_tx, mut event_rx) = mpsc::channel(4);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        // Desktop -> device clipboard (encrypted, sealed on channel 4).
        continuity
            .send_clipboard("out".into())
            .await
            .expect("send clipboard");
        let frame = next_data_frame(&mut device.transport).await;
        assert_eq!(frame.stream_id, STREAM_ID_CLIPBOARD);
        assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "out");

        // Device -> desktop notification.
        device
            .transport
            .send_notification(&NotificationMessage {
                id: 77,
                app_name: "Chat".into(),
                title: "Hi".into(),
                body: "there".into(),
                timestamp_ms: 5,
                supports_quick_reply: true,
                icon: None,
            })
            .await
            .expect("device send notification");
        let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        match event {
            LanEvent::Notification(payload) => {
                assert_eq!(payload.id, 77);
                assert_eq!(payload.app_name, "Chat");
                assert!(payload.supports_quick_reply);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // Quick reply travels back on the notifications channel.
        continuity
            .send_notification_reply(77, "on my way".into())
            .await
            .expect("reply");
        let frame = next_data_frame(&mut device.transport).await;
        assert_eq!(frame.stream_id, STREAM_ID_NOTIFICATIONS);
        let reply = QuickReply::decode(&frame.payload).unwrap();
        assert_eq!(reply.notification_id, 77);
        assert_eq!(reply.text, "on my way");

        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn first_pairing_stays_locked_until_sas_is_confirmed() {
        let device_identity = KeyPair::generate();
        let client_identity = KeyPair::generate();
        let mut device_config = QuicConfig::new(device_identity, "phone");
        // The device already trusts the desktop; the desktop first-pairs.
        device_config.expected_peer = Some(client_identity.public().0);
        let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
        let addr = server.local_addr().unwrap();
        let mut client_config = QuicConfig::new(client_identity, "desktop");
        client_config.capabilities = DESKTOP_LAN_CAPABILITIES;
        let accept = tokio::spawn(async move { server.accept().await });
        let client = connect(addr, client_config).await.expect("client connect");
        let mut device = accept.await.unwrap().unwrap();
        assert!(client.is_first_pairing());

        // Unconfirmed: every data channel is locked (clipboard, quick reply, file).
        let before = client.send_clipboard("blocked").await;
        assert!(before.is_err());

        let pairing = pair_session(&client);
        let continuity = Arc::new(ContinuityState::new());
        let (event_tx, _event_rx) = mpsc::channel(4);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;
        assert!(continuity.send_clipboard("blocked".into()).await.is_err());
        assert!(continuity
            .send_notification_reply(1, "blocked".into())
            .await
            .is_err());
        let digest = file_sha256(b"blocked");
        assert!(continuity
            .send_file(
                "ui-blocked".into(),
                "a.txt".into(),
                b"blocked".to_vec(),
                digest
            )
            .await
            .is_err());
        continuity.confirm_sas().await.expect("confirm_sas unlocks");
        continuity
            .send_clipboard("unlocked".into())
            .await
            .expect("send");
        let frame = next_data_frame(&mut device).await;
        assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "unlocked");
        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn negotiated_capabilities_are_the_desktop_intersection() {
        // Never advertise channels the desktop runtime cannot handle.
        assert_eq!(
            DESKTOP_LAN_CAPABILITIES & !openmirror_core::protocol::continuity::KNOWN_CAPABILITIES,
            0
        );
        let negotiation = CapabilityNegotiation {
            protocol_version: PROTOCOL_VERSION,
            capabilities: DESKTOP_LAN_CAPABILITIES,
            display_name: DISPLAY_NAME.into(),
        };
        assert!(negotiation.validate().is_ok());
        let (client, _device) = loopback().await;
        assert_eq!(client.capabilities(), DESKTOP_LAN_CAPABILITIES);
        // Video is not negotiated, so sending it fails closed.
        let error = client
            .send_video(&openmirror_core::transport::quic::QuicVideoFrame {
                seq: 0,
                timestamp_us: 0,
                codec: 0,
                is_keyframe: true,
                width: 2,
                height: 2,
                data: vec![1, 2, 3, 4],
            })
            .await;
        assert!(error.is_err());
    }

    #[derive(Default)]
    struct RecordingSink {
        samples: StdMutex<Vec<f32>>,
        device: StdMutex<String>,
    }

    impl AudioSink for RecordingSink {
        fn play(&self, samples: &[f32]) {
            self.samples
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend_from_slice(samples);
        }

        fn set_device(&self, device: &str) -> Result<(), String> {
            *self.device.lock().unwrap_or_else(|e| e.into_inner()) = device.to_string();
            Ok(())
        }

        fn list_devices(&self) -> Vec<crate::audio::AudioOutputDevice> {
            vec![crate::audio::AudioOutputDevice {
                name: "Loopback Output".into(),
                is_default: true,
            }]
        }
    }

    fn opus_frame(seq: u64) -> AudioFrame {
        AudioFrame {
            seq,
            timestamp_us: seq * 20_000,
            sample_rate_hz: openmirror_core::protocol::continuity::AUDIO_OPUS_SAMPLE_RATE_HZ,
            channels: 1,
            opus: openmirror_core::audio::decoder::OPUS_MONO_20MS_FIXTURE.to_vec(),
        }
    }

    #[tokio::test]
    async fn loopback_audio_plays_encrypted_opus_only_when_forwarding_is_enabled() {
        let (client, device) = loopback().await;
        let sink = Arc::new(RecordingSink::default());
        let continuity = Arc::new(ContinuityState::with_audio_sink(sink.clone()));
        let pairing = pair_session(&client);
        let (event_tx, _event_rx) = mpsc::channel(4);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        // Forwarding defaults off: valid encrypted frames decode but stay silent.
        for seq in 0..3 {
            device
                .transport
                .send_audio(&opus_frame(seq))
                .await
                .expect("send audio");
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(sink.samples.lock().unwrap().is_empty());

        // Enabling live forwarding unlocks playback (60 ms jitter prefill + decode).
        continuity.audio().set_forwarding(true);
        for seq in 10..13 {
            device
                .transport
                .send_audio(&opus_frame(seq))
                .await
                .expect("send audio");
        }
        let expected = 3 * openmirror_core::audio::PCM_SAMPLES_PER_FRAME * 2;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            if sink.samples.lock().unwrap().len() >= expected {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "decoded PCM never reached output"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        {
            let samples = sink.samples.lock().unwrap();
            assert_eq!(samples.len() % 2, 0);
            assert!(samples.iter().any(|s| s.abs() > 0.001));
        }
        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_desktop_sends_chunked_verified_file_with_progress() {
        let (client, mut device) = loopback().await;
        let pairing = pair_session(&client);
        let continuity = Arc::new(ContinuityState::new());
        let (event_tx, mut event_rx) = mpsc::channel(64);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        let data = b"hello openmirror file".to_vec();
        let size = data.len() as u64;
        let digest = file_sha256(&data);
        let sender_continuity = continuity.clone();
        let send_data = data.clone();
        let send_task = tokio::spawn(async move {
            sender_continuity
                .send_file("ui-transfer".into(), "note.txt".into(), send_data, digest)
                .await
        });

        let header_frame = next_data_frame(&mut device.transport).await;
        assert_eq!(header_frame.stream_id, STREAM_ID_FILE_TRANSFER);
        assert_eq!(header_frame.frame_type, FRAME_TYPE_FILE_TRANSFER_HEADER);
        let header = FileTransferHeader::decode(&header_frame.payload).unwrap();
        assert_eq!(header.file_name, "note.txt");
        assert_eq!(header.total_size, size);
        assert_eq!(header.sha256, digest);
        // Receiver acknowledges the header so the sender streams from offset 0.
        device
            .transport
            .send_file_resume(&FileResume {
                transfer_id: header.transfer_id,
                next_offset: 0,
            })
            .await
            .unwrap();

        let chunk_frame = next_data_frame(&mut device.transport).await;
        assert_eq!(chunk_frame.frame_type, FRAME_TYPE_FILE_CHUNK);
        let chunk = FileChunk::decode(&chunk_frame.payload).unwrap();
        assert_eq!(chunk.offset, 0);
        assert_eq!(chunk.data, data);

        let hash_frame = next_data_frame(&mut device.transport).await;
        assert_eq!(hash_frame.frame_type, FRAME_TYPE_FILE_HASH);
        let hash = FileHashHeader::decode(&hash_frame.payload).unwrap();
        assert_eq!(hash.offset, size);
        assert_eq!(hash.sha256, digest);
        tokio::time::timeout(Duration::from_secs(5), send_task)
            .await
            .expect("send task timeout")
            .expect("send task join")
            .expect("send file");

        let mut statuses = Vec::new();
        while let Ok(event) = event_rx.try_recv() {
            if let LanEvent::Transfer(payload) = event {
                statuses.push((payload.status, payload.transferred));
            }
        }
        assert!(statuses.contains(&("transferring".to_string(), 0)));
        assert!(statuses.contains(&("transferring".to_string(), data.len() as u64)));
        assert!(statuses.contains(&("completed".to_string(), data.len() as u64)));

        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_desktop_sender_resumes_from_peer_acknowledged_offset_after_interruption()
    {
        let (client, device) = loopback().await;
        let sender_pairing = pair_session(&client);
        let receiver_pairing = pair_session_for(&device.transport);
        let dir = tempfile::tempdir().unwrap();
        let sender = Arc::new(ContinuityState::new());
        let receiver = Arc::new(ContinuityState::new());
        receiver.set_transfer_dir(dir.path().to_path_buf());
        let (sender_tx, mut sender_events) = mpsc::channel(128);
        let (receiver_tx, mut receiver_events) = mpsc::channel(128);
        sender
            .install_lan(client, sender_pairing, true, "sender-fp".into(), sender_tx)
            .await;
        receiver
            .install_lan(
                device.transport,
                receiver_pairing,
                true,
                "receiver-fp".into(),
                receiver_tx,
            )
            .await;

        let data: Vec<u8> = (0..700_000usize).map(|i| (i % 251) as u8).collect();
        let digest = file_sha256(&data);
        let size = data.len() as u64;

        // First attempt is interrupted after the receiver has persisted a prefix.
        let first = tokio::spawn({
            let sender = sender.clone();
            let data = data.clone();
            async move {
                sender
                    .send_file("ui-resume-1".into(), "resume.bin".into(), data, digest)
                    .await
            }
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut cancelled = false;
        while Instant::now() < deadline {
            let event = tokio::time::timeout(Duration::from_secs(5), sender_events.recv())
                .await
                .expect("sender event timeout")
                .expect("sender event");
            if let LanEvent::Transfer(payload) = event {
                if payload.status == "transferring"
                    && payload.transferred > 0
                    && payload.transferred < size
                {
                    sender.cancel_transfer("ui-resume-1");
                    cancelled = true;
                    break;
                }
            }
        }
        assert!(cancelled, "first transfer never reached an interruptible chunk");
        let error = first
            .await
            .expect("first join")
            .expect_err("first transfer must be cancelled");
        assert!(error.contains("cancelled"));

        // Wait until the receiver has written the partial prefix to disk.
        let partial = loop {
            let event = tokio::time::timeout(Duration::from_secs(5), receiver_events.recv())
                .await
                .expect("receiver event timeout")
                .expect("receiver event");
            if let LanEvent::Transfer(payload) = event {
                if payload.status == "transferring"
                    && payload.transferred > 0
                    && payload.transferred < size
                {
                    break payload.transferred;
                }
            }
        };
        assert!(dir.path().join("resume.bin.part").exists());

        // Second attempt: the receiver advertises the partial offset via
        // FileResume; the sender streams only the remainder and SHA-256 passes.
        let second = tokio::spawn({
            let sender = sender.clone();
            let data = data.clone();
            async move {
                sender
                    .send_file("ui-resume-2".into(), "resume.bin".into(), data, digest)
                    .await
            }
        });
        tokio::time::timeout(Duration::from_secs(10), second)
            .await
            .expect("second send timeout")
            .expect("second join")
            .expect("resumed send succeeds");

        let mut sender_offsets = Vec::new();
        while let Ok(event) = sender_events.try_recv() {
            if let LanEvent::Transfer(payload) = event {
                if payload.id == "ui-resume-2" {
                    sender_offsets.push((payload.status, payload.transferred));
                }
            }
        }
        let first_second = sender_offsets
            .iter()
            .find(|(status, _)| status == "transferring")
            .map(|(status, offset)| (status.clone(), *offset))
            .expect("second transfer start event");
        assert_eq!(first_second.1, partial);
        assert!(first_second.1 > 0);
        assert!(sender_offsets.contains(&("completed".to_string(), size)));

        let completed = loop {
            let event = tokio::time::timeout(Duration::from_secs(5), receiver_events.recv())
                .await
                .expect("receiver event timeout")
                .expect("receiver event");
            if let LanEvent::Transfer(payload) = event {
                if payload.status == "completed" {
                    break payload;
                }
            }
        };
        assert_eq!(completed.name, "resume.bin");
        assert_eq!(completed.transferred, size);
        let path = completed.path.expect("final path");
        assert_eq!(std::fs::read(path).unwrap(), data);
        assert!(!dir.path().join("resume.bin.part").exists());
        assert!(!dir.path().join("resume.bin.part.meta").exists());

        sender.stop_lan().await;
        receiver.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_heartbeat_reply_and_abr_feedback_respect_bitrate_ceiling() {
        let (client, mut device) = loopback().await;
        let sink = Arc::new(RecordingSink::default());
        let continuity = Arc::new(ContinuityState::with_audio_sink(sink));
        continuity.audio().set_forwarding(true);
        continuity.audio().set_volume(100);
        continuity.audio().set_max_bitrate_kbps(4_000);
        let pairing = pair_session(&client);
        let (event_tx, _event_rx) = mpsc::channel(4);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        // The runtime sends a heartbeat request; answering it closes the RTT leg.
        let request = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let frame = device.transport.recv().await.expect("device recv");
                if frame.stream_id == STREAM_ID_HANDSHAKE
                    && frame.frame_type == FRAME_TYPE_HEARTBEAT
                {
                    let heartbeat = Heartbeat::decode(&frame.payload).expect("heartbeat");
                    if heartbeat.reply_to.is_none() {
                        return heartbeat;
                    }
                }
            }
        })
        .await
        .expect("heartbeat timeout");
        device
            .transport
            .send_heartbeat_reply(request.seq)
            .await
            .expect("heartbeat reply");

        // Five decoded/played 20 ms frames trigger one ABR feedback sample.
        for seq in 0..5 {
            device
                .transport
                .send_audio(&opus_frame(seq))
                .await
                .expect("send audio");
        }
        let feedback = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let frame = device.transport.recv().await.expect("device recv");
                if frame.frame_type == FRAME_TYPE_ABR_FEEDBACK {
                    return AbrFeedback::decode(&frame.payload).expect("feedback decode");
                }
            }
        })
        .await
        .expect("ABR feedback timeout");
        assert_eq!(feedback.seq, 0);
        assert!(
            (openmirror_core::protocol::continuity::ABR_MIN_BITRATE_KBPS..=4_000)
                .contains(&feedback.target_bitrate_kbps),
            "target {} exceeded ceiling",
            feedback.target_bitrate_kbps
        );
        assert!(feedback.rtt_us <= ABR_MAX_RTT_US);
        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_cancelled_file_transfer_stops_between_chunks() {
        let (client, _device) = loopback().await;
        let pairing = pair_session(&client);
        let continuity = Arc::new(ContinuityState::new());
        let (event_tx, _event_rx) = mpsc::channel(64);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;
        continuity.cancel_transfer("ui-cancel");
        let data = b"cancel me".to_vec();
        let error = continuity
            .send_file(
                "ui-cancel".into(),
                "cancel.txt".into(),
                data.clone(),
                file_sha256(&data),
            )
            .await
            .expect_err("cancelled transfer must fail");
        assert!(error.contains("cancelled"));
        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_desktop_receives_verified_file_and_writes_final_path() {
        let (client, mut device) = loopback().await;
        let pairing = pair_session(&client);
        let dir = tempfile::tempdir().unwrap();
        let continuity = Arc::new(ContinuityState::new());
        continuity.set_transfer_dir(dir.path().to_path_buf());
        let (event_tx, mut event_rx) = mpsc::channel(64);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        let data = b"incoming bytes".to_vec();
        let digest = file_sha256(&data);
        let transfer_id = 9u64;
        let sender = FileTransferSender::new(
            transfer_id,
            "incoming.txt",
            data.clone(),
            Some(4),
            Some(digest),
        )
        .unwrap();
        device
            .transport
            .send_file_header(&sender.header(0).unwrap())
            .await
            .unwrap();
        let resume_frame = next_data_frame(&mut device.transport).await;
        assert_eq!(resume_frame.stream_id, STREAM_ID_FILE_TRANSFER);
        assert_eq!(resume_frame.frame_type, FRAME_TYPE_FILE_RESUME);
        let resume = FileResume::decode(&resume_frame.payload).unwrap();
        assert_eq!(resume.transfer_id, transfer_id);
        assert_eq!(resume.next_offset, 0);

        let mut offset = 0;
        while let Some(chunk) = sender.chunk_at(offset) {
            device.transport.send_file_chunk(&chunk).await.unwrap();
            offset += chunk.data.len() as u64;
        }
        device
            .transport
            .send_file_hash(&sender.hash_at(offset).unwrap())
            .await
            .unwrap();

        let completed = loop {
            let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
                .await
                .expect("event timeout")
                .expect("event");
            if let LanEvent::Transfer(payload) = event {
                if payload.status == "completed" {
                    break payload;
                }
            }
        };
        assert_eq!(completed.id, "recv-9");
        assert_eq!(completed.name, "incoming.txt");
        assert_eq!(completed.transferred, data.len() as u64);
        let path = completed.path.expect("final path");
        assert_eq!(std::fs::read(path).unwrap(), data);
        assert!(!dir.path().join("incoming.txt.part").exists());
        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_runtime_drops_duplicate_clipboard_and_echo_loops() {
        let (client, mut device) = loopback().await;
        let pairing = pair_session(&client);
        let continuity = Arc::new(ContinuityState::new());
        let (event_tx, mut event_rx) = mpsc::channel(16);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        device.transport.send_clipboard("dup").await.unwrap();
        let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        assert_eq!(
            event,
            LanEvent::Clipboard(ClipboardRemotePayload { text: "dup".into() })
        );
        // Duplicate remote clipboard payload: dropped before emitting again.
        device.transport.send_clipboard("dup").await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(300), event_rx.recv())
                .await
                .is_err(),
            "duplicate clipboard must not be emitted twice"
        );

        device.transport.send_clipboard("fresh").await.unwrap();
        let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        assert_eq!(
            event,
            LanEvent::Clipboard(ClipboardRemotePayload {
                text: "fresh".into()
            })
        );

        // Desktop outgoing clipboard echoed back by the device: dropped.
        continuity
            .send_clipboard("out".into())
            .await
            .expect("send clipboard");
        let frame = next_data_frame(&mut device.transport).await;
        assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "out");

        device.transport.send_clipboard("out").await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(300), event_rx.recv())
                .await
                .is_err(),
            "echo of our own clipboard must not be emitted"
        );
        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_runtime_rejects_tampered_incoming_file_and_removes_partial() {
        let (client, mut device) = loopback().await;
        let pairing = pair_session(&client);
        let dir = tempfile::tempdir().unwrap();
        let continuity = Arc::new(ContinuityState::new());
        continuity.set_transfer_dir(dir.path().to_path_buf());
        let (event_tx, mut event_rx) = mpsc::channel(64);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        let original = b"original payload".to_vec();
        let mut tampered = original.clone();
        tampered[0] ^= 0xff;
        let sender = FileTransferSender::new(
            11,
            "bad.txt",
            original.clone(),
            None,
            Some(file_sha256(&original)),
        )
        .unwrap();

        device
            .transport
            .send_file_header(&sender.header(0).unwrap())
            .await
            .unwrap();
        let resume = next_data_frame(&mut device.transport).await;
        assert_eq!(resume.frame_type, FRAME_TYPE_FILE_RESUME);
        device
            .transport
            .send_file_chunk(&FileChunk {
                transfer_id: 11,
                offset: 0,
                data: tampered,
            })
            .await
            .unwrap();
        // Sender's original prefix hash no longer matches the tampered bytes.
        device
            .transport
            .send_file_hash(&sender.hash_at(original.len() as u64).unwrap())
            .await
            .unwrap();

        let error = loop {
            let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
                .await
                .expect("event timeout")
                .expect("event");
            if let LanEvent::Transfer(payload) = event {
                if payload.status == "error" {
                    break payload;
                }
            }
        };
        assert_eq!(error.id, "recv-11");
        assert!(error
            .error
            .unwrap_or_default()
            .contains("file hash verification failed"));
        assert!(!dir.path().join("bad.txt").exists());
        assert!(!dir.path().join("bad.txt.part").exists());
        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_runtime_rejects_oversized_incoming_file_payloads() {
        let (client, mut device) = loopback().await;
        let pairing = pair_session(&client);
        let dir = tempfile::tempdir().unwrap();
        let continuity = Arc::new(ContinuityState::new());
        continuity.set_transfer_dir(dir.path().to_path_buf());
        let (event_tx, mut event_rx) = mpsc::channel(64);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        let oversized = FileTransferHeader {
            transfer_id: 21,
            file_name: "huge.bin".into(),
            total_size: openmirror_core::transport::file_transfer::FILE_TRANSFER_MAX_BYTES + 1,
            chunk_size: openmirror_core::protocol::continuity::FILE_CHUNK_DEFAULT_BYTES as u32,
            resume_offset: 0,
            sha256: [0; 32],
        };
        device.transport.send_file_header(&oversized).await.unwrap();
        let error = loop {
            let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
                .await
                .expect("event timeout")
                .expect("event");
            if let LanEvent::Transfer(payload) = event {
                if payload.status == "error" {
                    break payload;
                }
            }
        };
        assert_eq!(error.id, "recv-21");
        assert!(error
            .error
            .unwrap_or_default()
            .contains("maximum transfer size"));
        assert!(!dir.path().join("huge.bin.part").exists());

        // Chunk larger than the header's negotiated chunk_size is rejected.
        let header = FileTransferHeader {
            transfer_id: 22,
            file_name: "over-chunk.bin".into(),
            total_size: 4,
            chunk_size: 4,
            resume_offset: 0,
            sha256: file_sha256(b"abcd"),
        };
        device.transport.send_file_header(&header).await.unwrap();
        let _resume = next_data_frame(&mut device.transport).await;
        device
            .transport
            .send_file_chunk(&FileChunk {
                transfer_id: 22,
                offset: 0,
                data: vec![0; 10],
            })
            .await
            .unwrap();
        let error = loop {
            let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
                .await
                .expect("event timeout")
                .expect("event");
            if let LanEvent::Transfer(payload) = event {
                if payload.status == "error" {
                    break payload;
                }
            }
        };
        assert_eq!(error.id, "recv-22");
        assert!(error
            .error
            .unwrap_or_default()
            .contains("exceeds negotiated chunk_size"));
        assert!(!dir.path().join("over-chunk.bin.part").exists());
        continuity.stop_lan().await;
    }

    #[tokio::test]
    async fn loopback_unplug_during_mirror_falls_back_to_lan_then_reports_idle() {
        let (client, mut device) = loopback().await;
        let pairing = pair_session(&client);
        let continuity = Arc::new(ContinuityState::new());
        let (event_tx, mut event_rx) = mpsc::channel(16);
        continuity
            .install_lan(client, pairing, true, "fp".into(), event_tx)
            .await;

        let up = continuity.usb_connected("MOCKUSB1");
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].handoff, "usb_active");

        // Unplug USB while mirroring: the live LAN leg takes over unchanged.
        let down = continuity.usb_lost("MOCKUSB1", true);
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].transport, "lan");
        assert_eq!(down[0].handoff, "lan_fallback");
        continuity
            .send_clipboard("still here".into())
            .await
            .expect("LAN fallback stays live");
        let frame = next_data_frame(&mut device.transport).await;
        assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "still here");

        // Then the LAN leg drops too: runtime emits handoff idle.
        device.transport.disconnect();
        let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        match event {
            LanEvent::Handoff(payload) => {
                assert_eq!(payload.handoff, "idle");
                assert_eq!(payload.transport, "lan");
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}
