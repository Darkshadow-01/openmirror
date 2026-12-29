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
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use base64::Engine;

use openmirror_core::discovery::pairing::{KeychainPeerPins, PeerPinStore};
use openmirror_core::protocol::continuity::{
    validate_file_name, HandoffAck, NotificationMessage, VideoCapabilities, VideoSettings,
    CAPABILITY_AUDIO, CAPABILITY_CLIPBOARD, CAPABILITY_CONTROL, CAPABILITY_FILE_TRANSFER,
    CAPABILITY_NOTIFICATIONS, CAPABILITY_VIDEO, FRAME_TYPE_HANDOFF_ACK, FRAME_TYPE_NOTIFICATION,
    STREAM_ID_CLIPBOARD, STREAM_ID_HANDSHAKE, STREAM_ID_NOTIFICATIONS, STREAM_ID_VIDEO,
    VIDEO_CODEC_H264, VIDEO_CODEC_H265,
};
use openmirror_core::protocol::control::parse_clipboard_event;
use openmirror_core::protocol::frame::FrameType;
use openmirror_core::storage::paired_devices::DEFAULT_DEVICE_PERMISSIONS;
use openmirror_core::transport::file_transfer::{verify_file_digest, FileTransferReceiver};
use openmirror_core::transport::handoff::HandoffMachine;
use openmirror_core::transport::quic::{IncomingFrame, QuicVideoFrame};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tokio::sync::Mutex;

use crate::audio::{AudioRuntime, AudioSink, CpalSink};
use crate::render::VideoSink;

use super::DatabaseState;

mod clipboard;
mod handoff;
mod lan_session;
mod transfers;

pub use clipboard::validate_clipboard_sync;
pub(crate) use lan_session::reconnect_saved_lan;
pub use lan_session::{
    cancel_lan_pairing, create_lan_pairing_qr, pair_lan_device, pair_lan_device_qr,
};

use handoff::fresh_session_id;

pub const EVENT_TRANSPORT_HANDOFF: &str = "transport:handoff";
pub const EVENT_CLIPBOARD_REMOTE: &str = "clipboard:remote";
pub const EVENT_NOTIFICATION_RECEIVED: &str = "notification:received";
pub const EVENT_TRANSFER_UPDATE: &str = "transfer:update";
pub const EVENT_VIDEO_CAPABILITIES: &str = "session:video-capabilities";

// Video is gated on the ffmpeg decoder feature.
#[cfg(feature = "ffmpeg")]
const VIDEO_LAN_CAPABILITY: u32 = CAPABILITY_VIDEO;
#[cfg(not(feature = "ffmpeg"))]
const VIDEO_LAN_CAPABILITY: u32 = 0;

/// Channels the desktop LAN peer can implement in this build (negotiated
/// intersection); `lan_capabilities` additionally requires the video sink.
/// Input control (touch/key/scroll/raw keycodes over channel 3) is always on.
pub(crate) const DESKTOP_LAN_CAPABILITIES: u32 = CAPABILITY_CLIPBOARD
    | CAPABILITY_NOTIFICATIONS
    | CAPABILITY_FILE_TRANSFER
    | CAPABILITY_AUDIO
    | CAPABILITY_CONTROL
    | VIDEO_LAN_CAPABILITY;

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
    /// `"queued"`, `"transferring"`, `"paused"`, `"completed"`, `"error"` or
    /// `"cancelled"`.
    pub status: String,
    pub error: Option<String>,
    pub path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LanPairingQrPayload {
    /// `openmirror://pair?...` URI to display as a QR code.
    pub uri: String,
    pub host: String,
    pub port: u16,
    pub expires_at_ms: u64,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoCodecSupportPayload {
    pub codec: String,
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u16,
    pub min_bitrate_kbps: u32,
    pub max_bitrate_kbps: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoCapabilitiesPayload {
    /// Paired-device fingerprint when the capability report is bound to a
    /// registry row (LAN, or a sole paired device over USB).
    pub fingerprint: Option<String>,
    /// Active USB ADB serial when the report arrived over USB.
    pub serial: Option<String>,
    pub codecs: Vec<VideoCodecSupportPayload>,
}

fn codec_name(codec: u8) -> &'static str {
    match codec {
        VIDEO_CODEC_H264 => "h264",
        VIDEO_CODEC_H265 => "h265",
        _ => "unknown",
    }
}

impl From<&VideoCapabilities> for VideoCapabilitiesPayload {
    fn from(caps: &VideoCapabilities) -> Self {
        Self {
            fingerprint: None,
            serial: None,
            codecs: caps
                .codecs
                .iter()
                .map(|support| VideoCodecSupportPayload {
                    codec: codec_name(support.codec).to_string(),
                    max_width: support.max_width,
                    max_height: support.max_height,
                    max_fps: support.max_fps,
                    min_bitrate_kbps: support.min_bitrate_kbps,
                    max_bitrate_kbps: support.max_bitrate_kbps,
                })
                .collect(),
        }
    }
}

/// Build a validated wire `VideoSettings` from stored registry prefs.
pub(crate) fn video_settings_from_prefs(
    codec: &str,
    max_size: u32,
    max_fps: u16,
    bitrate_kbps: u32,
) -> Result<VideoSettings, String> {
    let codec = match codec {
        "h264" => VIDEO_CODEC_H264,
        "h265" => VIDEO_CODEC_H265,
        other => return Err(format!("unknown codec: {other}")),
    };
    let settings = VideoSettings {
        codec,
        max_size,
        max_fps,
        bitrate_kbps,
    };
    settings.validate().map_err(|e| e.to_string())?;
    Ok(settings)
}

/// Event waiting to be emitted by the forwarding task (keeps the runtime
/// testable without a Tauri `AppHandle`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LanEvent {
    Handoff(TransportHandoffPayload),
    Clipboard(ClipboardRemotePayload),
    Notification(NotificationReceivedPayload),
    Transfer(TransferUpdatePayload),
    VideoCapabilities(VideoCapabilitiesPayload),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PairingAttempt {
    pub token: String,
    pub id: u64,
}

#[cfg(test)]
pub(super) struct PairingTestGate {
    pub reached: tokio::sync::Notify,
    pub release: tokio::sync::Notify,
}

/// Managed continuity state: the active LAN leg plus the handoff machine.
pub struct ContinuityState {
    inner: Mutex<Option<lan_session::LanHandle>>,
    handoff: StdMutex<HandoffMachine>,
    usb_serial: StdMutex<Option<String>>,
    last_clipboard_hash: StdMutex<Option<String>>,
    next_transfer_id: AtomicU64,
    cancelled_transfers: StdMutex<HashSet<String>>,
    paused_transfers: StdMutex<HashSet<String>>,
    pending_files: StdMutex<VecDeque<transfers::PendingFile>>,
    /// True once the active LAN leg is trusted/unlocked for data channels.
    unlocked: Arc<AtomicBool>,
    last_rtt_us: AtomicU32,
    last_abr_bitrate_kbps: AtomicU32,
    lan_target: StdMutex<Option<(String, u16, String)>>,
    last_error: StdMutex<Option<String>>,
    /// Paired-device feature switches for the active LAN leg (#92).
    active_permissions: Arc<AtomicU32>,
    active_fingerprint: StdMutex<Option<String>>,
    incoming_files: StdMutex<HashMap<u64, FileTransferReceiver>>,
    transfer_dir: StdMutex<Option<PathBuf>>,
    audio: Arc<AudioRuntime>,
    pin_store: Arc<dyn PeerPinStore + Send + Sync>,
    next_lan_id: AtomicU64,
    /// Identity of the currently installed LAN runtime task (0 = none).
    current_lan_id: AtomicU64,
    /// Serializes pairing attempt registration/cancellation with the final
    /// install step so a cancelled attempt cannot install its leg.
    pub(super) pairing_gate: tokio::sync::Mutex<()>,
    pub(super) pairing_attempt: StdMutex<Option<PairingAttempt>>,
    next_pairing_attempt: AtomicU64,
    #[cfg(test)]
    pub(super) pairing_gates: StdMutex<HashMap<String, Arc<PairingTestGate>>>,
    #[cfg(test)]
    test_identity: StdMutex<Option<openmirror_core::crypto::keypair::KeyPair>>,
    video_sink: StdMutex<Option<Arc<dyn VideoSink>>>,
    /// Last advertised encoder capabilities per paired-device fingerprint.
    video_capabilities: StdMutex<HashMap<String, VideoCapabilities>>,
    /// Persisted per-device prefs loaded for the active LAN leg (#101).
    lan_video_prefs: StdMutex<HashMap<String, VideoSettings>>,
    /// Active USB session's advertised identity/capabilities (#101).
    usb_video: StdMutex<Option<UsbVideoTrack>>,
}

#[derive(Clone, Debug)]
pub(crate) struct UsbVideoTrack {
    pub serial: String,
    pub fingerprint: Option<String>,
    pub capabilities: Option<VideoCapabilities>,
}

impl ContinuityState {
    pub fn new() -> Self {
        Self::with_audio_sink(Arc::new(CpalSink::new()))
    }

    /// Construct with an injected audio sink (hardware-free tests/loopback).
    pub fn with_audio_sink(sink: Arc<dyn AudioSink>) -> Self {
        Self::with_audio_sink_and_pins(sink, Arc::new(KeychainPeerPins::new()))
    }

    #[cfg(test)]
    pub(crate) fn with_pin_store(pins: Arc<dyn PeerPinStore + Send + Sync>) -> Self {
        Self::with_audio_sink_and_pins(Arc::new(CpalSink::new()), pins)
    }

    fn with_audio_sink_and_pins(
        sink: Arc<dyn AudioSink>,
        pin_store: Arc<dyn PeerPinStore + Send + Sync>,
    ) -> Self {
        Self {
            inner: Mutex::new(None),
            handoff: StdMutex::new(HandoffMachine::new(fresh_session_id())),
            usb_serial: StdMutex::new(None),
            last_clipboard_hash: StdMutex::new(None),
            next_transfer_id: AtomicU64::new(1),
            cancelled_transfers: StdMutex::new(HashSet::new()),
            paused_transfers: StdMutex::new(HashSet::new()),
            pending_files: StdMutex::new(VecDeque::new()),
            unlocked: Arc::new(AtomicBool::new(false)),
            last_rtt_us: AtomicU32::new(0),
            last_abr_bitrate_kbps: AtomicU32::new(0),
            lan_target: StdMutex::new(None),
            last_error: StdMutex::new(None),
            active_permissions: Arc::new(AtomicU32::new(DEFAULT_DEVICE_PERMISSIONS)),
            active_fingerprint: StdMutex::new(None),
            incoming_files: StdMutex::new(HashMap::new()),
            transfer_dir: StdMutex::new(None),
            audio: Arc::new(AudioRuntime::new(sink)),
            pin_store,
            next_lan_id: AtomicU64::new(1),
            current_lan_id: AtomicU64::new(0),
            pairing_gate: tokio::sync::Mutex::new(()),
            pairing_attempt: StdMutex::new(None),
            next_pairing_attempt: AtomicU64::new(1),
            #[cfg(test)]
            pairing_gates: StdMutex::new(HashMap::new()),
            #[cfg(test)]
            test_identity: StdMutex::new(None),
            video_sink: StdMutex::new(None),
            video_capabilities: StdMutex::new(HashMap::new()),
            lan_video_prefs: StdMutex::new(HashMap::new()),
            usb_video: StdMutex::new(None),
        }
    }

    pub fn audio(&self) -> &Arc<AudioRuntime> {
        &self.audio
    }

    pub(super) async fn begin_pairing_attempt(
        &self,
        token: Option<String>,
    ) -> Result<PairingAttempt, String> {
        let token = match token {
            Some(token) => {
                let token = token.trim();
                if token.is_empty()
                    || token.len() > 128
                    || !token
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    return Err("invalid pairing attempt token".into());
                }
                token.to_string()
            }
            None => String::new(),
        };
        let _gate = self.pairing_gate.lock().await;
        let id = self.next_pairing_attempt.fetch_add(1, Ordering::Relaxed);
        let token = if token.is_empty() {
            format!("auto-{id}")
        } else {
            token
        };
        let attempt = PairingAttempt { token, id };
        *self
            .pairing_attempt
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(attempt.clone());
        Ok(attempt)
    }

    #[cfg(test)]
    pub(super) fn set_test_identity(&self, identity: openmirror_core::crypto::keypair::KeyPair) {
        *self.test_identity.lock().unwrap_or_else(|e| e.into_inner()) = Some(identity);
    }

    #[cfg(test)]
    pub(super) fn set_pairing_test_gate(&self, token: &str, gate: Arc<PairingTestGate>) {
        self.pairing_gates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(token.to_string(), gate);
    }

    pub(super) async fn wait_pairing_test_gate(&self, token: &str) {
        #[cfg(test)]
        {
            let gate = self
                .pairing_gates
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(token)
                .cloned();
            if let Some(gate) = gate {
                gate.reached.notify_one();
                gate.release.notified().await;
            }
        }
        #[cfg(not(test))]
        let _ = token;
    }

    pub(super) async fn clear_pairing_attempt_if_current(&self, id: u64) -> bool {
        let _gate = self.pairing_gate.lock().await;
        self.clear_pairing_attempt_locked(id)
    }

    pub(super) fn clear_pairing_attempt_locked(&self, id: u64) -> bool {
        let mut guard = self
            .pairing_attempt
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|attempt| attempt.id == id) {
            guard.take();
            true
        } else {
            false
        }
    }

    pub(super) fn pairing_attempt_is_current(&self, id: u64) -> bool {
        self.pairing_attempt
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|attempt| attempt.id == id)
    }

    pub(super) fn is_current_lan_id(&self, id: u64) -> bool {
        id != 0 && self.current_lan_id.load(Ordering::Acquire) == id
    }

    pub(super) fn finish_lan_if_current(&self, id: u64) -> bool {
        self.current_lan_id
            .compare_exchange(id, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    }

    /// Clear shared LAN state only when `id` still owns it; a stale runtime
    /// task exiting after replacement leaves the new leg untouched.
    pub(super) async fn finish_lan_runtime(&self, id: u64) -> bool {
        if !self.finish_lan_if_current(id) {
            return false;
        }
        let mut guard = self.inner.lock().await;
        if guard.as_ref().is_some_and(|handle| handle.id == id) {
            self.set_unlocked(false);
            self.clear_lan_metrics();
            *self.lan_target.lock().unwrap_or_else(|e| e.into_inner()) = None;
            self.clear_active_permissions();
            *guard = None;
        }
        true
    }

    pub(super) async fn unpin_lan_fingerprint(&self, fingerprint: &str) {
        let store = self.pin_store.clone();
        let fp = fingerprint.to_string();
        let _ = tokio::task::spawn_blocking(move || store.unpin(&fp)).await;
    }

    /// True while a LAN session leg is installed and its command channel is
    /// still open (a dropped session task closes the channel).
    pub async fn lan_active(&self) -> bool {
        self.inner
            .lock()
            .await
            .as_ref()
            .is_some_and(|handle| !handle.is_closed())
    }

    #[cfg(any(feature = "ffmpeg", test))]
    pub(crate) fn set_video_sink(&self, sink: Arc<dyn VideoSink>) {
        *self.video_sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(sink);
    }

    pub(crate) fn video_sink(&self) -> Option<Arc<dyn VideoSink>> {
        self.video_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn store_video_capabilities(&self, fingerprint: &str, caps: VideoCapabilities) {
        self.video_capabilities
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(fingerprint.to_string(), caps);
    }

    pub fn video_capabilities_for(&self, fingerprint: &str) -> Option<VideoCapabilities> {
        self.video_capabilities
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(fingerprint)
            .cloned()
    }

    pub(crate) fn set_lan_video_prefs(&self, fingerprint: &str, settings: VideoSettings) {
        self.lan_video_prefs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(fingerprint.to_string(), settings);
    }

    fn lan_video_prefs_for(&self, fingerprint: &str) -> Option<VideoSettings> {
        self.lan_video_prefs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(fingerprint)
            .cloned()
    }

    pub(crate) fn store_usb_video_capabilities(
        &self,
        serial: &str,
        caps: VideoCapabilities,
    ) -> VideoCapabilitiesPayload {
        let mut guard = self.usb_video.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.as_ref().is_some_and(|track| track.serial == serial) {
            *guard = Some(UsbVideoTrack {
                serial: serial.to_string(),
                fingerprint: None,
                capabilities: None,
            });
        }
        let track = guard.as_mut().expect("just inserted");
        track.capabilities = Some(caps.clone());
        if let Some(fingerprint) = track.fingerprint.clone() {
            self.store_video_capabilities(&fingerprint, caps.clone());
        }
        let fingerprint = track.fingerprint.clone();
        drop(guard);
        let mut payload = VideoCapabilitiesPayload::from(&caps);
        payload.serial = Some(serial.to_string());
        payload.fingerprint = fingerprint;
        payload
    }

    /// Bind the active USB session to its paired-device fingerprint. Returns
    /// the capability payload once both identity and capabilities are known.
    pub(crate) fn store_usb_video_identity(
        &self,
        serial: &str,
        fingerprint: &str,
    ) -> Option<VideoCapabilitiesPayload> {
        let mut guard = self.usb_video.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.as_ref().is_some_and(|track| track.serial == serial) {
            *guard = Some(UsbVideoTrack {
                serial: serial.to_string(),
                fingerprint: None,
                capabilities: None,
            });
        }
        let track = guard.as_mut().expect("just inserted");
        track.fingerprint = Some(fingerprint.to_string());
        let caps = track.capabilities.clone()?;
        drop(guard);
        self.store_video_capabilities(fingerprint, caps.clone());
        let mut payload = VideoCapabilitiesPayload::from(&caps);
        payload.serial = Some(serial.to_string());
        payload.fingerprint = Some(fingerprint.to_string());
        Some(payload)
    }

    pub(crate) fn clear_usb_video_capabilities(&self, serial: &str) {
        let mut guard = self.usb_video.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|track| track.serial == serial) {
            *guard = None;
        }
    }

    pub(crate) fn usb_video_capabilities(&self) -> Option<(String, VideoCapabilities)> {
        let guard = self.usb_video.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().and_then(|track| {
            track
                .capabilities
                .clone()
                .map(|caps| (track.serial.clone(), caps))
        })
    }

    /// Fingerprint bound to the active USB session, if identity was reported.
    pub(crate) fn usb_video_fingerprint(&self) -> Option<String> {
        let guard = self.usb_video.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().and_then(|track| track.fingerprint.clone())
    }

    pub(crate) fn usb_video_serial(&self) -> Option<String> {
        let guard = self.usb_video.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|track| track.serial.clone())
    }

    fn supported_lan_capabilities(&self) -> u32 {
        let mut capabilities = DESKTOP_LAN_CAPABILITIES;
        if self
            .video_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            capabilities |= CAPABILITY_VIDEO;
        } else {
            capabilities &= !CAPABILITY_VIDEO;
        }
        capabilities
    }

    /// Capabilities advertised to the peer; video stays off until a decoder
    /// sink is attached (the renderer on ffmpeg builds).
    #[cfg(test)]
    pub(crate) fn lan_capabilities(&self) -> u32 {
        self.supported_lan_capabilities() & self.active_permissions.load(Ordering::Relaxed)
    }

    /// Capabilities for a connecting paired device before its session installs.
    pub(crate) fn lan_capabilities_for_permissions(&self, permissions: u32) -> u32 {
        self.supported_lan_capabilities() & permissions
    }

    pub(super) fn set_unlocked(&self, unlocked: bool) {
        self.unlocked.store(unlocked, Ordering::Relaxed);
    }

    pub(super) fn is_unlocked(&self) -> bool {
        self.unlocked.load(Ordering::Relaxed)
    }

    /// Current handoff route/state and key epoch for diagnostics.
    pub fn handoff_snapshot(&self) -> (String, u64) {
        let machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
        (machine.state().as_str().to_string(), machine.key_epoch())
    }

    pub(super) fn set_last_rtt_us(&self, rtt_us: u32) {
        self.last_rtt_us.store(rtt_us, Ordering::Relaxed);
    }

    pub(super) fn set_last_rtt_us_if_current(&self, lan_id: u64, rtt_us: u32) {
        if self.is_current_lan_id(lan_id) {
            self.set_last_rtt_us(rtt_us);
        }
    }

    /// Most recent LAN heartbeat RTT in milliseconds, if measured.
    pub fn last_rtt_ms(&self) -> Option<u32> {
        let us = self.last_rtt_us.load(Ordering::Relaxed);
        (us > 0).then_some(us.saturating_add(999) / 1000)
    }

    pub(super) fn set_abr_bitrate_kbps(&self, kbps: u32) {
        self.last_abr_bitrate_kbps.store(kbps, Ordering::Relaxed);
    }

    pub(super) fn set_abr_bitrate_kbps_if_current(&self, lan_id: u64, kbps: u32) {
        if self.is_current_lan_id(lan_id) {
            self.set_abr_bitrate_kbps(kbps);
        }
    }

    /// Latest LAN ABR target bitrate reported to the device, if any.
    pub fn abr_bitrate_kbps(&self) -> Option<u32> {
        let kbps = self.last_abr_bitrate_kbps.load(Ordering::Relaxed);
        (kbps > 0).then_some(kbps)
    }

    pub(super) fn clear_lan_metrics(&self) {
        self.last_rtt_us.store(0, Ordering::Relaxed);
        self.last_abr_bitrate_kbps.store(0, Ordering::Relaxed);
    }

    pub(super) fn set_lan_target(&self, host: String, port: u16, fingerprint: String) {
        *self.lan_target.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((host, port, fingerprint));
    }

    /// Active LAN target `(host, port, fingerprint)` for diagnostics probes.
    pub fn lan_target(&self) -> Option<(String, u16, String)> {
        self.lan_target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Record a stable error slug (never free text) for diagnostics.
    pub fn record_error(&self, code: &str) {
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(code.to_string());
    }

    pub fn clear_last_error(&self) {
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_active_permissions(&self, fingerprint: &str, mask: u32) {
        *self
            .active_fingerprint
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(fingerprint.to_string());
        self.active_permissions.store(mask, Ordering::Relaxed);
    }

    /// Apply an updated paired-device permission mask to the live LAN leg.
    pub fn apply_device_permissions(&self, fingerprint: &str, mask: u32) {
        if self
            .active_fingerprint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            == Some(fingerprint)
        {
            self.active_permissions.store(mask, Ordering::Relaxed);
        }
    }

    pub(super) fn clear_active_permissions(&self) {
        *self
            .active_fingerprint
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        self.active_permissions
            .store(DEFAULT_DEVICE_PERMISSIONS, Ordering::Relaxed);
    }

    /// Inbound/outbound feature gate for the active paired device.
    pub fn allows(&self, capability: u32) -> bool {
        self.active_permissions.load(Ordering::Relaxed) & capability != 0
    }

    /// USB sessions fall back to the safe defaults (only screen + control)
    /// until a paired-device LAN session has loaded explicit switches.
    pub fn usb_allows(&self, capability: u32) -> bool {
        let active = self
            .active_fingerprint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        let mask = if active {
            self.active_permissions.load(Ordering::Relaxed)
        } else {
            DEFAULT_DEVICE_PERMISSIONS
        };
        mask & capability != 0
    }

    /// Override the incoming file directory (tests); defaults to
    /// `~/Downloads/OpenMirror`.
    #[cfg(any(test, feature = "test-bridge"))]
    pub fn set_transfer_dir(&self, dir: PathBuf) {
        *self.transfer_dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    }
}

impl Default for ContinuityState {
    fn default() -> Self {
        Self::new()
    }
}

/// Decode one incoming LAN frame into a UI event (or `None` when the frame is
/// not a client-facing channel or fails validation; fail closed).
pub fn dispatch_incoming(
    frame: IncomingFrame,
    handoff: &StdMutex<HandoffMachine>,
    serial_fallback: &str,
    continuity: &ContinuityState,
) -> Option<LanEvent> {
    if !continuity.is_unlocked() {
        return None;
    }
    match (frame.stream_id, frame.frame_type) {
        (STREAM_ID_CLIPBOARD, kind) if kind == FrameType::ControlEvent as u32 => {
            if !continuity.allows(CAPABILITY_CLIPBOARD) {
                return None;
            }
            let text = parse_clipboard_event(&frame.payload).ok()?;
            if !continuity.accept_incoming_clipboard(&text) {
                return None;
            }
            Some(LanEvent::Clipboard(ClipboardRemotePayload { text }))
        }
        (STREAM_ID_NOTIFICATIONS, FRAME_TYPE_NOTIFICATION) => {
            if !continuity.allows(CAPABILITY_NOTIFICATIONS) {
                return None;
            }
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

/// Runtime-scoped dispatch: a stale LAN task can never consume frames or
/// mutate shared handoff state after its handle has been replaced.
pub(super) fn dispatch_incoming_for_lan(
    frame: IncomingFrame,
    handoff: &StdMutex<HandoffMachine>,
    serial_fallback: &str,
    continuity: &ContinuityState,
    lan_id: u64,
) -> Option<LanEvent> {
    if !continuity.is_current_lan_id(lan_id) {
        return None;
    }
    dispatch_incoming(frame, handoff, serial_fallback, continuity)
}

/// Decode, validate and render one incoming video frame; wrong channel/type,
/// malformed/oversized payloads and missing sinks fail closed without render.
pub(super) fn dispatch_video_frame(frame: &IncomingFrame, continuity: &ContinuityState) {
    if frame.stream_id != STREAM_ID_VIDEO || frame.frame_type != FrameType::VideoFrame as u32 {
        return;
    }
    if !continuity.is_unlocked() {
        return;
    }
    if !continuity.allows(CAPABILITY_VIDEO) {
        return;
    }
    match QuicVideoFrame::decode(&frame.payload) {
        Ok(video) => {
            if let Some(sink) = continuity.video_sink() {
                if let Err(error) =
                    sink.feed_video(&video.data, video.width, video.height, video.timestamp_us)
                {
                    tracing::warn!(%error, "[lan] LAN video frame dropped by renderer");
                }
            }
        }
        Err(error) => tracing::warn!(%error, "[lan] rejected malformed LAN video frame"),
    }
}

pub(super) fn dispatch_video_frame_for_lan(
    frame: &IncomingFrame,
    continuity: &ContinuityState,
    lan_id: u64,
) {
    if !continuity.is_current_lan_id(lan_id) {
        return;
    }
    dispatch_video_frame(frame, continuity);
}

/// Shared command body: validate the clipboard digest and ship it over LAN.
pub async fn sync_clipboard_command(
    continuity: &ContinuityState,
    text: String,
    sha256: String,
) -> Result<(), String> {
    validate_clipboard_sync(&text, &sha256)?;
    continuity.send_clipboard(text).await
}

/// Shared command body: validate, hash-check and queue one drag-dropped file.
/// Returns as soon as it is queued; `transfer:update` events drive progress.
pub async fn send_file_command(
    continuity: &ContinuityState,
    transfer_id: String,
    file_name: String,
    data_base64: String,
    sha256: String,
) -> Result<(), String> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(data_base64.as_bytes())
        .map_err(|_| "file data is not valid base64".to_string())?;
    validate_file_name(&file_name).map_err(|e| e.to_string())?;
    let digest = verify_file_digest(&data, &sha256)?;
    continuity
        .send_file(transfer_id, file_name, data, digest)
        .await
}

/// Shared command body: cancel an in-flight or queued outgoing file transfer.
pub fn cancel_file_transfer_command(
    continuity: &ContinuityState,
    transfer_id: String,
) -> Result<(), String> {
    if transfer_id.is_empty() || transfer_id.len() > 128 {
        return Err("invalid transfer id".into());
    }
    continuity.cancel_transfer(&transfer_id);
    Ok(())
}

/// Shared command body: pause a queued/in-flight outgoing transfer.
pub async fn pause_file_transfer_command(
    continuity: &ContinuityState,
    transfer_id: String,
) -> Result<(), String> {
    if transfer_id.is_empty() || transfer_id.len() > 128 {
        return Err("invalid transfer id".into());
    }
    continuity.pause_transfer(&transfer_id);
    continuity.pump_lan().await;
    Ok(())
}

/// Shared command body: resume a paused outgoing transfer.
pub async fn resume_file_transfer_command(
    continuity: &ContinuityState,
    transfer_id: String,
) -> Result<(), String> {
    if transfer_id.is_empty() || transfer_id.len() > 128 {
        return Err("invalid transfer id".into());
    }
    continuity.resume_transfer(&transfer_id);
    continuity.pump_lan().await;
    Ok(())
}

/// Last advertised video encoder capabilities for a paired device (#101).
/// `None` means the device has not connected in this app run yet; the UI
/// then allows saving protocol-valid prefs but cannot prove support.
#[tauri::command]
#[specta::specta]
pub fn get_device_video_capabilities(
    fingerprint: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Option<VideoCapabilitiesPayload> {
    let caps = continuity.video_capabilities_for(&fingerprint)?;
    let mut payload = VideoCapabilitiesPayload::from(&caps);
    payload.fingerprint = Some(fingerprint);
    Some(payload)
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
    sync_clipboard_command(continuity.inner(), text, sha256).await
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
    continuity.send_notification_reply(id, text).await
}

/// Queue one drag-and-dropped file for the paired device over the encrypted
/// LAN file channel. The caller supplies the SHA-256 of the bytes; mismatches
/// are rejected before anything is queued. Files queued while offline or
/// behind another transfer start automatically when the LAN leg is ready.
#[tauri::command]
#[specta::specta]
pub async fn send_file(
    transfer_id: String,
    file_name: String,
    data_base64: String,
    sha256: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_file_command(
        continuity.inner(),
        transfer_id,
        file_name,
        data_base64,
        sha256,
    )
    .await
}

/// Cancel an in-flight or queued outgoing file transfer.
#[tauri::command]
#[specta::specta]
pub fn cancel_file_transfer(
    transfer_id: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    cancel_file_transfer_command(continuity.inner(), transfer_id)
}

/// Pause an in-flight or queued outgoing file transfer.
#[tauri::command]
#[specta::specta]
pub async fn pause_file_transfer(
    transfer_id: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    pause_file_transfer_command(continuity.inner(), transfer_id).await
}

/// Resume a paused outgoing file transfer from its acknowledged offset.
#[tauri::command]
#[specta::specta]
pub async fn resume_file_transfer(
    transfer_id: String,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    resume_file_transfer_command(continuity.inner(), transfer_id).await
}

#[cfg(test)]
mod tests;
