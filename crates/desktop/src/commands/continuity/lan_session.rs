use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openmirror_core::crypto::keystore::IdentityStore;
use openmirror_core::discovery::pairing::{expected_peer, PairingSession, PairingStatus};
use openmirror_core::discovery::qr_pairing::{
    now_ms, QrPairingMode, QrPairingOffer, QR_PAIRING_DEFAULT_TTL_MS,
    QR_PAIRING_MAX_FAILED_ATTEMPTS,
};
use openmirror_core::discovery::{discovery_fingerprint, LanEndpoint, Platform};
use openmirror_core::error::TransportError;
#[cfg(test)]
use openmirror_core::protocol::continuity::KNOWN_CAPABILITIES;
use openmirror_core::protocol::continuity::{
    validate_file_name, FileResume, Heartbeat, QuickReply, VideoCapabilities, VideoSettings,
    ABR_MAX_RTT_US, CAPABILITY_AUDIO, CAPABILITY_CLIPBOARD, CAPABILITY_CONTROL,
    CAPABILITY_FILE_TRANSFER, CAPABILITY_NOTIFICATIONS, CAPABILITY_VIDEO, FRAME_TYPE_AUDIO,
    FRAME_TYPE_FILE_RESUME, FRAME_TYPE_HEARTBEAT, FRAME_TYPE_VIDEO_CAPABILITIES, STREAM_ID_AUDIO,
    STREAM_ID_FILE_TRANSFER, STREAM_ID_HANDSHAKE, STREAM_ID_VIDEO,
};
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
    dispatch_incoming_for_lan, dispatch_video_frame_for_lan, video_settings_from_prefs,
    ContinuityState, DatabaseState, LanEvent, LanPairingPayload, LanPairingQrPayload,
    VideoCapabilitiesPayload, EVENT_CLIPBOARD_REMOTE, EVENT_NOTIFICATION_RECEIVED,
    EVENT_TRANSFER_UPDATE, EVENT_TRANSPORT_HANDOFF, EVENT_VIDEO_CAPABILITIES,
};
use crate::commands::session::{finish_stop_session, stop_session_inner_unlocked};
use crate::render::Renderer;
use crate::{ActiveSession, ActiveTransport, SessionState};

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

pub(super) enum LanCommand {
    ConfirmSas(oneshot::Sender<Result<(), String>>),
    CommitCapabilities(oneshot::Sender<Result<(), String>>),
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
    pub(super) id: u64,
    cmd_tx: mpsc::Sender<LanCommand>,
    task: tokio::task::JoinHandle<()>,
    pairing: PairingSession,
    trusted: bool,
    fingerprint: String,
    /// Backend session serial that owns this leg (e.g. the USB serial for a
    /// fallback reconnect); direct LAN sessions own themselves by fingerprint.
    owner: Option<String>,
    /// Pairing attempt that installed this leg, so cancellation can stop only
    /// the leg created by the cancelled attempt.
    pub(super) pairing_token: Option<String>,
    /// Session generation this leg is bound to (USB owner or direct LAN).
    generation: Option<u64>,
    event_tx: mpsc::Sender<LanEvent>,
}

impl LanHandle {
    pub(super) fn is_closed(&self) -> bool {
        self.cmd_tx.is_closed()
    }
}

#[derive(Debug)]
pub(crate) struct ConfirmedLanSas {
    pub(crate) endpoint: LanEndpoint,
    pub(crate) id: u64,
    pub(crate) pinned: bool,
}

impl ContinuityState {
    fn lan_handle_authorized(active: &Option<ActiveSession>, handle: &LanHandle) -> bool {
        let Some(session) = active.as_ref() else {
            return false;
        };
        let owner_matches = match &handle.owner {
            Some(owner) => session.serial == *owner && session.transport == ActiveTransport::Usb,
            None => {
                session.serial == handle.fingerprint && session.transport == ActiveTransport::Lan
            }
        };
        owner_matches
            && handle
                .generation
                .is_none_or(|generation| session.generation == generation)
    }

    async fn lan_id_is_authorized(
        &self,
        id: u64,
        state: &SessionState,
        expected: &ActiveSession,
    ) -> bool {
        let active = state.active_session.lock().await;
        if active.as_ref() != Some(expected) {
            return false;
        }
        let guard = self.inner.lock().await;
        guard
            .as_ref()
            .is_some_and(|handle| handle.id == id && Self::lan_handle_authorized(&active, handle))
    }

    async fn load_identity(&self) -> Result<openmirror_core::crypto::keypair::KeyPair, String> {
        #[cfg(test)]
        if let Some(identity) = self
            .test_identity
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Ok(identity);
        }
        tokio::task::spawn_blocking(|| {
            IdentityStore::new()
                .and_then(|store| store.load_or_generate())
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| format!("identity task failed: {e}"))?
    }

    /// Confirm the SAS of a pending first pairing: pins the peer key in the
    /// OS keychain and unlocks the LAN data channels. Returns the paired
    /// endpoint so the caller can register it; `None` when no LAN session
    /// exists (USB-only `verify_fingerprint`).
    #[cfg(test)]
    pub async fn confirm_sas(
        &self,
        state: &SessionState,
    ) -> Result<Option<ConfirmedLanSas>, String> {
        let expected = state.active_session_snapshot().await;
        self.confirm_sas_for(state, expected.as_ref()).await
    }

    /// Confirm SAS only while the exact `expected` session generation still
    /// owns the LAN leg. Any ownership loss rolls back a new pin and relocks.
    pub(crate) async fn confirm_sas_for(
        &self,
        state: &SessionState,
        expected: Option<&ActiveSession>,
    ) -> Result<Option<ConfirmedLanSas>, String> {
        let (id, endpoint, pairing, already_trusted) = {
            let guard = self.inner.lock().await;
            let Some(handle) = guard.as_ref() else {
                return Ok(None);
            };
            (
                handle.id,
                handle.pairing.endpoint().clone(),
                handle.pairing.clone(),
                handle.trusted,
            )
        };
        let Some(expected) = expected else {
            return Err("LAN session is no longer active".into());
        };
        if !self.lan_id_is_authorized(id, state, expected).await {
            return Err("LAN session is no longer active".into());
        }
        let rx = {
            let guard = self.inner.lock().await;
            let Some(handle) = guard.as_ref() else {
                return Err("LAN session closed".into());
            };
            if handle.id != id {
                return Err("LAN session changed during SAS confirmation".into());
            }
            let (tx, rx) = oneshot::channel();
            if handle
                .cmd_tx
                .send(LanCommand::ConfirmSas(tx))
                .await
                .is_err()
            {
                return Err("LAN session is not running".into());
            }
            rx
        };
        let confirmed = rx
            .await
            .map_err(|_| "LAN session closed".to_string())
            .and_then(|result| result);
        if let Err(error) = confirmed {
            self.stop_lan_matching(Some(id), None).await;
            return Err(error);
        }
        if !self.lan_id_is_authorized(id, state, expected).await {
            self.stop_lan_matching(Some(id), None).await;
            return Err("LAN session is no longer active".into());
        }
        let mut pinned_now = false;
        if !already_trusted {
            let pin_store = self.pin_store.clone();
            let pin_result =
                tokio::task::spawn_blocking(move || pairing.confirm(pin_store.as_ref(), true))
                    .await
                    .map_err(|e| format!("pairing task failed: {e}"))
                    .and_then(|result| result.map_err(|e| e.to_string()));
            match pin_result {
                Ok(status) => pinned_now = status == PairingStatus::Trusted,
                Err(error) => {
                    self.stop_lan_matching(Some(id), None).await;
                    return Err(error);
                }
            }
        }
        if !self.lan_id_is_authorized(id, state, expected).await {
            if pinned_now {
                self.unpin_lan_fingerprint(&endpoint.fingerprint_hex).await;
            }
            self.stop_lan_matching(Some(id), None).await;
            return Err("LAN session changed during SAS confirmation".into());
        }
        // Commit buffered pre-SAS capabilities now that transport + pin are
        // confirmed, while the app runtime is still locked.
        let commit_result = {
            let guard = self.inner.lock().await;
            let send_result = match guard.as_ref() {
                None => Err("LAN session closed".to_string()),
                Some(handle) if handle.id != id => {
                    Err("LAN session changed during SAS confirmation".to_string())
                }
                Some(handle) => {
                    let (tx, rx) = oneshot::channel();
                    match handle.cmd_tx.send(LanCommand::CommitCapabilities(tx)).await {
                        Ok(()) => Ok(rx),
                        Err(_) => Err("LAN session is not running".to_string()),
                    }
                }
            };
            drop(guard);
            match send_result {
                Ok(rx) => rx
                    .await
                    .map_err(|_| "LAN session closed".to_string())
                    .and_then(|result| result),
                Err(error) => Err(error),
            }
        };
        if let Err(error) = commit_result {
            if pinned_now {
                self.unpin_lan_fingerprint(&endpoint.fingerprint_hex).await;
            }
            self.stop_lan_matching(Some(id), None).await;
            return Err(error);
        }
        let authorization_ok = {
            let active = state.active_session.lock().await;
            let mut guard = self.inner.lock().await;
            let authorized = active.as_ref() == Some(expected)
                && guard.as_ref().is_some_and(|handle| {
                    handle.id == id && Self::lan_handle_authorized(&active, handle)
                });
            if !authorized {
                false
            } else {
                let handle = guard.as_mut().expect("authorized handle is present");
                handle.trusted = true;
                self.set_unlocked(true);
                let established = if already_trusted {
                    None
                } else {
                    self.establish_lan(&endpoint.fingerprint_hex)
                };
                let event_tx = handle.event_tx.clone();
                drop(guard);
                drop(active);
                if let Some(payload) = established {
                    let _ = event_tx.send(LanEvent::Handoff(payload)).await;
                }
                true
            }
        };
        if !authorization_ok {
            if pinned_now {
                self.unpin_lan_fingerprint(&endpoint.fingerprint_hex).await;
            }
            self.stop_lan_matching(Some(id), None).await;
            return Err("LAN session changed during SAS confirmation".into());
        }
        self.pump_lan().await;
        if let Some(prefs) = self.lan_video_prefs_for(&endpoint.fingerprint_hex) {
            if let Err(error) = self
                .send_lan_video_settings(&endpoint.fingerprint_hex, prefs)
                .await
            {
                tracing::warn!(%error, "[lan] deferred video settings send failed");
            }
        }
        Ok(Some(ConfirmedLanSas {
            endpoint,
            id,
            pinned: pinned_now,
        }))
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
    #[cfg(test)]
    pub(crate) async fn install_lan_with_permissions(
        self: &Arc<Self>,
        transport: QuicTransport,
        pairing: PairingSession,
        trusted: bool,
        fingerprint: String,
        permissions: u32,
        event_tx: mpsc::Sender<LanEvent>,
    ) {
        self.install_lan_full(
            transport,
            pairing,
            trusted,
            fingerprint,
            permissions,
            event_tx,
            None,
            None,
            None,
        )
        .await;
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn install_lan_for_owner(
        self: &Arc<Self>,
        transport: QuicTransport,
        pairing: PairingSession,
        trusted: bool,
        fingerprint: String,
        event_tx: mpsc::Sender<LanEvent>,
        owner: String,
        owner_generation: u64,
    ) {
        self.install_lan_for_owner_with_permissions(
            transport,
            pairing,
            trusted,
            fingerprint,
            KNOWN_CAPABILITIES,
            event_tx,
            owner,
            owner_generation,
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn install_lan_for_owner_with_permissions(
        self: &Arc<Self>,
        transport: QuicTransport,
        pairing: PairingSession,
        trusted: bool,
        fingerprint: String,
        permissions: u32,
        event_tx: mpsc::Sender<LanEvent>,
        owner: String,
        owner_generation: u64,
    ) {
        self.install_lan_full(
            transport,
            pairing,
            trusted,
            fingerprint,
            permissions,
            event_tx,
            Some(owner),
            None,
            Some(owner_generation),
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn install_lan_for_pairing(
        self: &Arc<Self>,
        transport: QuicTransport,
        pairing: PairingSession,
        trusted: bool,
        fingerprint: String,
        permissions: u32,
        event_tx: mpsc::Sender<LanEvent>,
        pairing_token: String,
        session_generation: u64,
    ) {
        self.install_lan_full(
            transport,
            pairing,
            trusted,
            fingerprint,
            permissions,
            event_tx,
            None,
            Some(pairing_token),
            Some(session_generation),
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn install_lan_full(
        self: &Arc<Self>,
        transport: QuicTransport,
        pairing: PairingSession,
        trusted: bool,
        fingerprint: String,
        permissions: u32,
        event_tx: mpsc::Sender<LanEvent>,
        owner: Option<String>,
        pairing_token: Option<String>,
        generation: Option<u64>,
    ) {
        let id = self.next_lan_id.fetch_add(1, Ordering::Relaxed);
        let handoff_serial = owner.clone().unwrap_or_else(|| fingerprint.clone());
        let (cmd_tx, cmd_rx) = mpsc::channel(COMMAND_QUEUE);
        let handle_event_tx = event_tx.clone();
        let task = tokio::spawn(run_lan_session(
            transport,
            fingerprint.clone(),
            handoff_serial,
            cmd_rx,
            event_tx,
            self.clone(),
            id,
        ));
        let previous = {
            let mut guard = self.inner.lock().await;
            let previous = guard.take();
            self.current_lan_id.store(id, Ordering::Release);
            self.set_unlocked(trusted);
            self.set_active_permissions(&fingerprint, permissions);
            self.clear_lan_metrics();
            *guard = Some(LanHandle {
                id,
                cmd_tx,
                task,
                pairing,
                trusted,
                fingerprint,
                owner,
                pairing_token,
                generation,
                event_tx: handle_event_tx,
            });
            previous
        };
        if let Some(mut previous) = previous {
            let _ = previous.cmd_tx.send(LanCommand::Stop).await;
            if tokio::time::timeout(STOP_TIMEOUT, &mut previous.task)
                .await
                .is_err()
            {
                previous.task.abort();
                let _ = previous.task.await;
            }
        }
    }

    #[cfg(test)]
    pub(crate) async fn abort_current_lan_task_for_test(&self) {
        let guard = self.inner.lock().await;
        if let Some(handle) = guard.as_ref() {
            handle.task.abort();
        }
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
    #[cfg(test)]
    pub async fn stop_lan(&self) {
        self.stop_lan_matching(None, None).await;
    }

    /// Stop the LAN leg only when it belongs to `fingerprint`; a stale stop
    /// for another session is a no-op.
    pub async fn stop_lan_for(&self, fingerprint: &str) -> bool {
        self.stop_lan_matching(None, Some(fingerprint)).await
    }

    pub(crate) async fn stop_lan_matching(
        &self,
        id: Option<u64>,
        fingerprint: Option<&str>,
    ) -> bool {
        let handle = {
            let mut guard = self.inner.lock().await;
            if let Some(expected) = fingerprint {
                if !guard.as_ref().is_some_and(|handle| {
                    handle.fingerprint == expected || handle.owner.as_deref() == Some(expected)
                }) {
                    return false;
                }
            }
            if let Some(expected) = id {
                if !guard.as_ref().is_some_and(|handle| handle.id == expected) {
                    return false;
                }
            }
            self.set_unlocked(false);
            self.clear_lan_metrics();
            *self.lan_target.lock().unwrap_or_else(|e| e.into_inner()) = None;
            self.clear_active_permissions();
            let taken = guard.take();
            if let Some(handle) = taken.as_ref() {
                let _ = self.current_lan_id.compare_exchange(
                    handle.id,
                    0,
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                );
            }
            taken
        };
        if let Some(mut handle) = handle {
            let _ = handle.cmd_tx.send(LanCommand::Stop).await;
            if tokio::time::timeout(STOP_TIMEOUT, &mut handle.task)
                .await
                .is_err()
            {
                handle.task.abort();
                let _ = handle.task.await;
            }
        }
        true
    }

    /// Send one input sequence over the active LAN control channel. Returns
    /// `Ok(false)` when no LAN leg is installed so the caller can use the USB
    /// control sender; a failed LAN send is returned as `Err` (no silent
    /// fallback across transports).
    pub async fn send_control(&self, events: &[ControlEvent]) -> Result<bool, String> {
        let guard = self.inner.lock().await;
        let Some(handle) = guard.as_ref() else {
            return Ok(false);
        };
        if handle.is_closed() {
            return Err("LAN session is not running".into());
        }
        if !self.allows(CAPABILITY_CONTROL) {
            return Err("control is disabled for this device".into());
        }
        if !self.is_unlocked() {
            return Err("LAN session is not authorized".into());
        }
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
        settings.validate().map_err(|e| e.to_string())?;
        self.set_lan_video_prefs(fingerprint, settings.clone());
        let guard = self.inner.lock().await;
        let Some(handle) = guard.as_ref() else {
            return Ok(false);
        };
        if handle.fingerprint != fingerprint {
            return Ok(false);
        }
        if handle.is_closed() {
            return Err("LAN session is not running".into());
        }
        if !self.allows(CAPABILITY_VIDEO) {
            return Err("video is disabled for this device".into());
        }
        if !self.is_unlocked() {
            return Err("LAN session is not authorized".into());
        }
        // Wait for the device's capability report before transmitting; the
        // runtime sends the stored selection as soon as it arrives.
        let Some(caps) = self.video_capabilities_for(fingerprint) else {
            return Ok(false);
        };
        let effective = caps.clamp_settings(&settings).map_err(|e| e.to_string())?;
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
        let guard = self.inner.lock().await;
        let Some(handle) = guard.as_ref() else {
            return Err("LAN session is not running".into());
        };
        if handle.is_closed() {
            return Err("LAN session is not running".into());
        }
        if !self.allows(CAPABILITY_CLIPBOARD) {
            return Err("clipboard is disabled for this device".into());
        }
        if !self.is_unlocked() {
            return Err("LAN session is not authorized".into());
        }
        self.note_outgoing_clipboard(&text);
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
        let guard = self.inner.lock().await;
        match guard.as_ref() {
            Some(handle) => {
                if handle.is_closed() {
                    return Err("LAN session is not running".into());
                }
                if !self.allows(CAPABILITY_FILE_TRANSFER) {
                    return Err("file transfer is disabled for this device".into());
                }
                if !self.is_unlocked() {
                    return Err("LAN session is not authorized".into());
                }
            }
            None => {
                // Deliberate offline queue is only for an explicitly permitted
                // real device; a finished session clears the active fingerprint.
                let active_device = self
                    .active_fingerprint
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_some();
                if !active_device {
                    return Err("LAN session is not running".into());
                }
                if !self.allows(CAPABILITY_FILE_TRANSFER) {
                    return Err("file transfer is disabled for this device".into());
                }
            }
        }
        drop(guard);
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
        let guard = self.inner.lock().await;
        let handle = guard
            .as_ref()
            .ok_or_else(|| "LAN session is not running".to_string())?;
        if handle.is_closed() {
            return Err("LAN session is not running".into());
        }
        if !self.allows(CAPABILITY_NOTIFICATIONS) {
            return Err("notifications are disabled for this device".into());
        }
        if !self.is_unlocked() {
            return Err("LAN session is not authorized".into());
        }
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
    lan_id: u64,
) -> bool {
    if !continuity.is_current_lan_id(lan_id) {
        return false;
    }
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
    lan_id: u64,
) {
    let feedback = audio.feedback(runtime, rtt_us);
    continuity.set_abr_bitrate_kbps_if_current(lan_id, feedback.target_bitrate_kbps);
    if let Err(error) = transport.send_abr_feedback(&feedback).await {
        tracing::debug!(%error, "[lan] ABR feedback send failed");
    }
}

/// Owns the LAN transport for one session: reads frames, answers commands,
/// plays encrypted Opus audio on a 20 ms cadence, runs heartbeat/ABR feedback,
/// and emits `transport:handoff` `idle` when the leg drops.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_lan_session(
    mut transport: QuicTransport,
    fingerprint: String,
    handoff_serial: String,
    mut cmd_rx: mpsc::Receiver<LanCommand>,
    event_tx: mpsc::Sender<LanEvent>,
    continuity: Arc<ContinuityState>,
    lan_id: u64,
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
    let mut active: Option<ActiveSend> = None;
    // #101: capability reports received before SAS confirmation are held in
    // this session task and committed only once the session is unlocked.
    let mut pending_video_capabilities: Option<VideoCapabilities> = None;

    loop {
        if !continuity.is_current_lan_id(lan_id) {
            break;
        }
        if active.is_none()
            && continuity.is_current_lan_id(lan_id)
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
        // A replacement may have installed a newer leg while we were waiting
        // in select; do not process one queued frame/command/tick as stale.
        if !continuity.is_current_lan_id(lan_id) {
            break;
        }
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
                                    continuity.set_last_rtt_us_if_current(lan_id, last_rtt_us);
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
                    if !continuity.is_unlocked() || !continuity.allows(CAPABILITY_AUDIO) {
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
                            lan_id,
                        )
                        .await;
                    }
                } else if frame.stream_id == STREAM_ID_VIDEO
                    && frame.frame_type == FrameType::VideoFrame as u32
                {
                    dispatch_video_frame_for_lan(&frame, &continuity, lan_id);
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
                        lan_id,
                    )
                    .await
                    {
                        break;
                    }
                } else if frame.stream_id == STREAM_ID_FILE_TRANSFER
                    && frame.frame_type == FRAME_TYPE_FILE_RESUME
                {
                    if !continuity.is_current_lan_id(lan_id)
                        || !continuity.is_unlocked()
                        || !continuity.allows(CAPABILITY_FILE_TRANSFER)
                    {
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
                    if continuity.is_current_lan_id(lan_id)
                        && continuity.is_unlocked()
                        && continuity.allows(CAPABILITY_FILE_TRANSFER)
                    {
                        handle_incoming_file_frame(&mut transport, frame, &continuity, &event_tx)
                            .await;
                    }
                    continue;
                } else if let Some(event) = dispatch_incoming_for_lan(
                    frame,
                    &continuity.handoff,
                    &handoff_serial,
                    &continuity,
                    lan_id,
                ) {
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
            Step::Command(Some(LanCommand::CommitCapabilities(reply))) => {
                let mut event_closed = false;
                if let Some(caps) = pending_video_capabilities.take() {
                    event_closed = !commit_lan_video_capabilities(
                        &transport,
                        &continuity,
                        &event_tx,
                        &fingerprint,
                        caps,
                        false,
                        lan_id,
                    )
                    .await;
                }
                let _ = reply.send(if event_closed {
                    Err("LAN event channel closed".to_string())
                } else {
                    Ok(())
                });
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
                if continuity.is_unlocked()
                    && audio.play_tick(&continuity.audio)
                    && audio.wants_feedback()
                {
                    send_audio_feedback(
                        &transport,
                        &mut audio,
                        &continuity.audio,
                        last_rtt_us,
                        &continuity,
                        lan_id,
                    )
                    .await;
                }
            }
            Step::Send => {
                if !continuity.is_unlocked() {
                    continue;
                }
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

    // Requeue a partially-sent file when this leg is still the active one or
    // was explicitly stopped (current id cleared to 0) so the next leg resumes
    // it. A leg replaced by a newer install (nonzero different id) must not
    // leak its transfer into the new session.
    let current_id = continuity
        .current_lan_id
        .load(std::sync::atomic::Ordering::Acquire);
    if current_id == lan_id || current_id == 0 {
        if let Some(send) = active.take() {
            continuity.requeue_transfer(send.into_pending());
        }
    }
    let was_current = continuity.finish_lan_runtime(lan_id).await;
    if was_current {
        let lost = {
            let mut machine = continuity.handoff.lock().unwrap_or_else(|e| e.into_inner());
            machine.lan_lost()
        };
        if let Some(transition) = lost {
            let payload = continuity.handoff_payload(&handoff_serial, &transition);
            let _ = event_tx.send(LanEvent::Handoff(payload)).await;
        }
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

const PAIRING_STALE_ERROR: &str = "LAN pairing was cancelled or superseded";

fn validate_pairing_token(token: &str) -> Result<String, String> {
    let token = token.trim();
    if token.is_empty()
        || token.len() > 128
        || !token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid pairing attempt token".into());
    }
    Ok(token.to_string())
}

pub(super) async fn cancel_lan_pairing_for(
    token: &str,
    continuity: &Arc<ContinuityState>,
    state: &SessionState,
    renderer: Option<&Renderer>,
    db_state: &DatabaseState,
    app: Option<&AppHandle>,
) -> Result<bool, String> {
    let _pairing_gate = continuity.pairing_gate.lock().await;
    {
        let mut guard = continuity
            .pairing_attempt
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|attempt| attempt.token == token) {
            guard.take();
            return Ok(true);
        }
    }
    let _lifecycle = state.lifecycle.lock().await;
    let installed = {
        let guard = continuity.inner.lock().await;
        guard
            .as_ref()
            .filter(|handle| handle.pairing_token.as_deref() == Some(token))
            .map(|handle| (handle.id, handle.fingerprint.clone()))
    };
    let Some((id, fingerprint)) = installed else {
        return Ok(false);
    };
    if let Some(outcome) =
        stop_session_inner_unlocked(&fingerprint, state, renderer, continuity, db_state).await?
    {
        if let Some(app) = app {
            finish_stop_session(&fingerprint, outcome, app, false).await;
        }
    } else {
        continuity.stop_lan_matching(Some(id), None).await;
    }
    Ok(true)
}

/// Cancel an in-flight LAN pairing attempt. Only the attempt matching the
/// token is cancelled; a later attempt or active session is untouched.
#[tauri::command]
#[specta::specta]
pub async fn cancel_lan_pairing(
    attempt_token: String,
    continuity: State<'_, Arc<ContinuityState>>,
    db_state: State<'_, Arc<DatabaseState>>,
    state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    app: AppHandle,
) -> Result<(), String> {
    let token = validate_pairing_token(&attempt_token)?;
    cancel_lan_pairing_for(
        &token,
        continuity.inner(),
        state.inner(),
        Some(renderer.inner().as_ref()),
        db_state.inner(),
        Some(&app),
    )
    .await?;
    Ok(())
}

/// Record a QR parse/expiry failure only when the supplied token belongs to
/// the current pairing attempt or installed LAN session; stale callbacks from
/// an older attempt must not overwrite the current diagnostics error.
async fn record_pairing_error_if_current(
    continuity: &ContinuityState,
    state: &SessionState,
    attempt_token: Option<&str>,
    code: &str,
) {
    let token = attempt_token.map(str::trim).filter(|t| !t.is_empty());
    let _pairing_gate = continuity.pairing_gate.lock().await;
    if let Some(token) = token {
        let attempt = continuity
            .pairing_attempt
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|attempt| attempt.token.clone());
        if let Some(current) = attempt {
            if current != token {
                return;
            }
        } else {
            let installed = continuity
                .inner
                .lock()
                .await
                .as_ref()
                .map(|handle| handle.pairing_token.clone());
            match installed {
                Some(Some(current)) if current == token => {}
                Some(_) => return,
                None if state.active_session_snapshot().await.is_some() => return,
                None => {}
            }
        }
    }
    continuity.record_error(code);
}

/// QR pairing: the Android device scans/pastes the desktop URI, bounds the
/// HMAC proof to both identities, and both sides pin the peer key.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
#[specta::specta]
pub async fn pair_lan_device_qr(
    uri: String,
    label: Option<String>,
    attempt_token: Option<String>,
    continuity: State<'_, Arc<ContinuityState>>,
    db_state: State<'_, Arc<DatabaseState>>,
    state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    app: AppHandle,
) -> Result<LanPairingPayload, String> {
    pair_lan_device_qr_inner(
        uri,
        label,
        attempt_token,
        continuity.inner().clone(),
        db_state.inner(),
        state.inner(),
        Some(renderer.inner().as_ref()),
        Some(app),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn pair_lan_device_qr_inner(
    uri: String,
    label: Option<String>,
    attempt_token: Option<String>,
    continuity: Arc<ContinuityState>,
    db_state: &Arc<DatabaseState>,
    state: &SessionState,
    renderer: Option<&Renderer>,
    app: Option<AppHandle>,
) -> Result<LanPairingPayload, String> {
    if let Some(token) = attempt_token.as_deref() {
        validate_pairing_token(token)?;
    }
    let offer = match QrPairingOffer::parse_uri(&uri) {
        Ok(offer) => offer,
        Err(error) => {
            let message = error.to_string();
            record_pairing_error_if_current(
                &continuity,
                state,
                attempt_token.as_deref(),
                lan_error_slug(&message),
            )
            .await;
            return Err(message);
        }
    };
    if offer.is_expired(now_ms()) {
        record_pairing_error_if_current(
            &continuity,
            state,
            attempt_token.as_deref(),
            "pairing_expired",
        )
        .await;
        return Err("pairing QR code has expired".into());
    }
    let host = offer.host().to_string();
    let port = offer.port();
    pair_lan_device_inner(
        host,
        port,
        label,
        attempt_token,
        continuity,
        db_state,
        state,
        renderer,
        app,
        Some(offer),
    )
    .await
}

/// Pair and connect to a LAN device over encrypted QUIC (PHASE_2 §1/§5).
/// Returns the 6-word SAS; a first pairing stays locked until
/// `verify_fingerprint` confirms it.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
#[specta::specta]
pub async fn pair_lan_device(
    host: String,
    port: u16,
    label: Option<String>,
    attempt_token: Option<String>,
    continuity: State<'_, Arc<ContinuityState>>,
    db_state: State<'_, Arc<DatabaseState>>,
    state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    app: AppHandle,
) -> Result<LanPairingPayload, String> {
    pair_lan_device_inner(
        host,
        port,
        label,
        attempt_token,
        continuity.inner().clone(),
        db_state.inner(),
        state.inner(),
        Some(renderer.inner().as_ref()),
        Some(app),
        None,
    )
    .await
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

/// Reconnect the saved, pinned LAN endpoint for the USB device that was just
/// lost. Only an endpoint whose fingerprint matches the lost USB identity is
/// tried (a new pairing always requires SAS; failures stay on USB loss).
/// Returns the installed fingerprint.
pub(crate) async fn reconnect_saved_lan(
    continuity: &Arc<ContinuityState>,
    db_state: &Arc<DatabaseState>,
    session_state: &SessionState,
    app: Option<&AppHandle>,
    owner_serial: &str,
    generation: u64,
    expected_fingerprint: Option<&str>,
) -> Result<String, String> {
    let Some(expected_fingerprint) = expected_fingerprint else {
        return Err("USB device fingerprint unknown; refusing LAN fallback".into());
    };
    let saved = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.list_lan_endpoints().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|endpoint| endpoint.fingerprint_hex == expected_fingerprint)
            .collect::<Vec<_>>()
    };
    if saved.is_empty() {
        return Err("no saved LAN endpoint for this device".into());
    }
    let identity = continuity.load_identity().await?;
    let mut last_error = "no trusted saved LAN endpoint".to_string();
    for endpoint in saved {
        if !session_state
            .is_active_session_generation(owner_serial, ActiveTransport::Usb, generation)
            .await
        {
            return Err("session changed before LAN reconnect".into());
        }
        let permissions = {
            let guard = db_state.db.lock().await;
            guard
                .as_ref()
                .and_then(|db| {
                    db.get_paired_device_permissions(&endpoint.fingerprint_hex)
                        .ok()
                })
                .unwrap_or(DEFAULT_DEVICE_PERMISSIONS)
        };
        let expected = {
            let probe = endpoint.clone();
            let store = continuity.pin_store.clone();
            tokio::task::spawn_blocking(move || expected_peer(store.as_ref(), &probe))
                .await
                .map_err(|e| format!("pin lookup task failed: {e}"))?
                .map_err(|e| e.to_string())?
        };
        let Some(expected) = expected else {
            continue;
        };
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
                if fingerprint != expected_fingerprint {
                    last_error = "connected device does not match the USB identity".into();
                    continue;
                }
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
                let _lifecycle = session_state.lifecycle.lock().await;
                if !session_state
                    .is_active_session_generation(owner_serial, ActiveTransport::Usb, generation)
                    .await
                {
                    return Err("session changed during LAN reconnect".into());
                }
                let _ = continuity.audio().apply_settings(&app_settings);
                continuity.stop_lan_for(owner_serial).await;
                let (event_tx, event_rx) = mpsc::channel(EVENT_QUEUE);
                if let Some(app_handle) = app {
                    tokio::spawn(forward_events(event_rx, app_handle.clone()));
                } else {
                    tokio::spawn(async move {
                        let mut event_rx = event_rx;
                        while event_rx.recv().await.is_some() {}
                    });
                }
                continuity
                    .install_lan_for_owner_with_permissions(
                        transport,
                        pairing,
                        true,
                        fingerprint.clone(),
                        permissions,
                        event_tx,
                        owner_serial.to_string(),
                        generation,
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

#[allow(clippy::too_many_arguments)]
pub(super) async fn pair_lan_device_inner(
    host: String,
    port: u16,
    label: Option<String>,
    attempt_token: Option<String>,
    continuity: Arc<ContinuityState>,
    db_state: &Arc<DatabaseState>,
    session_state: &SessionState,
    renderer: Option<&Renderer>,
    app: Option<AppHandle>,
    qr_offer: Option<QrPairingOffer>,
) -> Result<LanPairingPayload, String> {
    let attempt = match continuity.begin_pairing_attempt(attempt_token).await {
        Ok(attempt) => attempt,
        Err(error) => return Err(error),
    };
    let result = run_pair_lan_attempt(
        host,
        port,
        label,
        attempt.clone(),
        continuity.clone(),
        db_state,
        session_state,
        renderer,
        app,
        qr_offer,
    )
    .await;
    if let Err(error) = &result {
        if continuity
            .clear_pairing_attempt_if_current(attempt.id)
            .await
        {
            continuity.record_error(lan_error_slug(error));
        }
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn run_pair_lan_attempt(
    host: String,
    port: u16,
    label: Option<String>,
    attempt: super::PairingAttempt,
    continuity: Arc<ContinuityState>,
    db_state: &Arc<DatabaseState>,
    session_state: &SessionState,
    renderer: Option<&Renderer>,
    app: Option<AppHandle>,
    qr_offer: Option<QrPairingOffer>,
) -> Result<LanPairingPayload, String> {
    let stale = || PAIRING_STALE_ERROR.to_string();
    let is_current = || continuity.pairing_attempt_is_current(attempt.id);
    validate_lan_target(&host, port)?;
    if let Some(offer) = &qr_offer {
        if offer.is_expired(now_ms()) {
            return Err("pairing QR code has expired".into());
        }
    }

    let identity = continuity.load_identity().await?;
    if !is_current() {
        return Err(stale());
    }
    if let Some(offer) = &qr_offer {
        if offer.desktop_public() != identity.public() {
            return Err("pairing QR code was generated for a different desktop identity".into());
        }
        if offer.is_expired(now_ms()) {
            return Err("pairing QR code has expired".into());
        }
    }
    let using_qr = qr_offer.is_some();
    let pairing_mode = qr_offer
        .map(|offer| {
            QrPairingMode::new(offer, QR_PAIRING_MAX_FAILED_ATTEMPTS)
                .map(|mode| Arc::new(StdMutex::new(mode)))
        })
        .transpose()
        .map_err(|e| e.to_string())?;

    let saved = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.list_lan_endpoints().ok())
            .and_then(|list| list.into_iter().find(|e| e.host == host && e.port == port))
    };
    if !is_current() {
        return Err(stale());
    }
    let expected = match saved.clone() {
        Some(endpoint) => Some({
            let store = continuity.pin_store.clone();
            tokio::task::spawn_blocking(move || expected_peer(store.as_ref(), &endpoint))
                .await
                .map_err(|e| format!("pin lookup task failed: {e}"))?
                .map_err(|e| e.to_string())?
        }),
        None => None,
    };
    if !is_current() {
        return Err(stale());
    }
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
    if !is_current() {
        return Err(stale());
    }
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
    // Deterministic test seam: pause after connect before any commit side effect.
    continuity.wait_pairing_test_gate(&attempt.token).await;
    if !is_current() {
        return Err(stale());
    }

    let peer_key =
        openmirror_core::crypto::keypair::PublicKey::from_slice(&transport.peer_identity())
            .map_err(|e| e.to_string())?;
    let fingerprint = discovery_fingerprint(&peer_key);
    let pin_store = continuity.pin_store.clone();
    let pinned = {
        let fp = fingerprint.clone();
        let store = pin_store.clone();
        tokio::task::spawn_blocking(move || store.pinned_key(&fp))
            .await
            .map_err(|e| format!("pin lookup task failed: {e}"))?
            .map_err(|e| e.to_string())?
    };
    if !is_current() {
        return Err(stale());
    }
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
    let commit_endpoint = endpoint.clone();
    let pairing =
        PairingSession::begin(endpoint, identity.public(), peer_key).map_err(|e| e.to_string())?;
    let sas = pairing.sas().to_string();

    let mut pinned_now = false;
    if using_qr && !trusted {
        if !is_current() {
            return Err(stale());
        }
        // Authenticate the transport before persisting the QR auto-pin: a
        // failed handshake/SAS must leave no pin behind.
        transport.confirm_sas().await.map_err(|e| e.to_string())?;
        if !is_current() {
            return Err(stale());
        }
        let pairing_for_pin = pairing.clone();
        let store = pin_store.clone();
        let status =
            tokio::task::spawn_blocking(move || pairing_for_pin.confirm(store.as_ref(), true))
                .await
                .map_err(|e| format!("pairing task failed: {e}"))?
                .map_err(|e| e.to_string())?;
        pinned_now = status == PairingStatus::Trusted;
        if !is_current() {
            if pinned_now {
                continuity.unpin_lan_fingerprint(&fingerprint).await;
            }
            return Err(stale());
        }
        // Reconnect is unnecessary; keep the authenticated transport alive.
        trusted = true;
    } else if trusted {
        if !is_current() {
            return Err(stale());
        }
        transport.confirm_sas().await.map_err(|e| e.to_string())?;
        if !is_current() {
            return Err(stale());
        }
    }

    let app_settings = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.get_app_settings().ok())
            .unwrap_or_default()
    };
    let permissions = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.get_paired_device_permissions(&fingerprint).ok())
            .unwrap_or(DEFAULT_DEVICE_PERMISSIONS)
    };

    let commit_continuity = continuity.clone();
    let commit_fingerprint = fingerprint.clone();
    let commit_label = label.clone();
    let commit_sas = sas.clone();
    let commit_token = attempt.token.clone();
    let attempt_id = attempt.id;
    let commit_app = app.clone();
    let commit_result: Result<
        (
            LanPairingPayload,
            Option<openmirror_core::protocol::continuity::VideoSettings>,
        ),
        String,
    > = async move {
        if !commit_continuity.pairing_attempt_is_current(attempt_id) {
            return Err(PAIRING_STALE_ERROR.to_string());
        }
        let pairing_gate = commit_continuity.pairing_gate.lock().await;
        if !commit_continuity.pairing_attempt_is_current(attempt_id) {
            return Err(PAIRING_STALE_ERROR.to_string());
        }
        let lifecycle = session_state.lifecycle.lock().await;
        if !commit_continuity.pairing_attempt_is_current(attempt_id) {
            return Err(PAIRING_STALE_ERROR.to_string());
        }
        if !commit_continuity.clear_pairing_attempt_locked(attempt_id) {
            return Err(PAIRING_STALE_ERROR.to_string());
        }
        if let Some(previous) = session_state.active_session_snapshot().await {
            if let Some(outcome) = stop_session_inner_unlocked(
                &previous.serial,
                session_state,
                renderer,
                &commit_continuity,
                db_state,
            )
            .await?
            {
                if let Some(app_handle) = commit_app.as_ref() {
                    finish_stop_session(&previous.serial, outcome, app_handle, false).await;
                }
            }
        }
        let (event_tx, event_rx) = mpsc::channel(EVENT_QUEUE);
        if let Some(app_handle) = commit_app.clone() {
            tokio::spawn(forward_events(event_rx, app_handle));
        } else {
            tokio::spawn(async move {
                let mut event_rx = event_rx;
                while event_rx.recv().await.is_some() {}
            });
        }
        let _ = commit_continuity.audio().apply_settings(&app_settings);
        let session_generation = session_state
            .activate_lan_session(&commit_fingerprint, trusted)
            .await;
        commit_continuity
            .install_lan_for_pairing(
                transport,
                pairing,
                trusted,
                commit_fingerprint.clone(),
                permissions,
                event_tx.clone(),
                commit_token.clone(),
                session_generation,
            )
            .await;
        commit_continuity.set_lan_target(target_host, port, commit_fingerprint.clone());
        commit_continuity.clear_last_error();

        let saved_video_prefs = {
            let guard = db_state.db.lock().await;
            if let Some(db) = guard.as_ref() {
                if trusted {
                    if let Err(e) = db.upsert_paired_device(
                        &commit_fingerprint,
                        &commit_label,
                        platform.as_str(),
                    ) {
                        tracing::warn!("[db] failed to register paired device: {e}");
                    }
                }
                if let Err(e) = db.close_all_open_sessions("replaced") {
                    tracing::warn!("[db] failed to close previous session history: {e}");
                }
                if let Err(e) = db.record_session_start(&commit_fingerprint, "lan") {
                    tracing::warn!("[db] failed to record session history: {e}");
                }
                if let Err(e) = db.save_lan_endpoint(&commit_endpoint) {
                    tracing::warn!("[db] failed to save paired LAN endpoint: {e}");
                }
                db.get_paired_device(&commit_fingerprint)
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
        if let Some(prefs) = saved_video_prefs.clone() {
            commit_continuity.set_lan_video_prefs(&commit_fingerprint, prefs);
        }
        if trusted {
            if let Some(payload) = commit_continuity.establish_lan(&commit_fingerprint) {
                let _ = event_tx.send(LanEvent::Handoff(payload)).await;
            }
        }
        drop(lifecycle);
        drop(pairing_gate);
        Ok((
            LanPairingPayload {
                fingerprint: commit_fingerprint,
                label: commit_label,
                sas: commit_sas,
                trusted,
            },
            saved_video_prefs,
        ))
    }
    .await;

    match commit_result {
        Ok((payload, Some(prefs))) if trusted => {
            if let Err(error) = continuity
                .send_lan_video_settings(&fingerprint, prefs)
                .await
            {
                tracing::warn!(%error, "[lan] persisted video settings send failed");
            }
            Ok(payload)
        }
        Ok((payload, _)) => Ok(payload),
        Err(error) => {
            if pinned_now {
                continuity.unpin_lan_fingerprint(&fingerprint).await;
            }
            Err(error)
        }
    }
}
