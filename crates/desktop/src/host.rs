//! Host Pairing, Trust, reconnect, and session state over an injected Link seam.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::error::ProtocolError;
use openmirror_core::notification::decode_notification;
use openmirror_core::pairing::{
    decode_pairing_message, encode_pairing_message, PairingConfirm, PairingHello, PairingHost,
    PairingMessage, PairingPayload, Role,
};
use openmirror_core::session::{
    decode_session_handshake, encode_session_handshake, EncryptedSession, SessionHandshakeMessage,
    SessionHello, SessionResponder, SessionState, SessionStateMachine,
};
use openmirror_core::trust::{Endpoint, TrustStore, TrustedPeer};
use openmirror_core::video::{
    encode_video_capability, encode_video_feedback, VideoCapability, VideoFeedback,
};
use openmirror_core::wire::{
    decode_trust_revoke, encode_control, encode_trust_revoke, ControlEvent, Frame, FrameKind,
    TouchAction, TouchEvent,
};

use crate::backoff::{Backoff, DEFAULT_RECONNECT_INITIAL, DEFAULT_RECONNECT_MAX};
use crate::link::should_switch_link;
pub use crate::link::{Link, LinkKind};
use crate::video::{select_h264_decoder, DecodedFrame, VideoPipeline};

const DEFAULT_PEER_NAME: &str = "Android phone";
pub const NOTIFICATION_BANNER_DURATION_MS: u64 = 5_000;
pub const MAX_NOTIFICATION_BANNERS: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostNotification {
    pub id: u64,
    pub app_label: String,
    pub title: String,
    pub text: String,
    pub expires_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostStatus {
    Disconnected,
    PairingSas {
        sas_digits: String,
        sas_words: String,
        host_confirmed: bool,
    },
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSnapshot {
    pub status: HostStatus,
    pub qr_json: Option<String>,
    pub qr_expires_at: Option<u64>,
    pub peer_name: Option<String>,
    pub error: Option<String>,
    pub adb_status: Option<String>,
    pub can_send_control: bool,
    pub link_kind: Option<LinkKind>,
    pub retry_in_ms: Option<u64>,
    pub trusted_peers: Vec<TrustedPeer>,
    pub notifications: Vec<HostNotification>,
}

struct PendingPairing {
    host: PairingHost,
    /// `None` for USB pairing, which is gated by the in-person SAS instead of a QR expiry.
    expires_at: Option<u64>,
    sas_digits: String,
    sas_words: String,
    host_confirmed: bool,
}

struct PendingSession {
    responder: SessionResponder,
    device_name: Option<String>,
}

pub struct HostSession {
    identity: KeyPair,
    trust: Box<dyn TrustStore>,
    endpoint: Endpoint,
    state: SessionStateMachine,
    qr_payload: PairingPayload,
    pairing: Option<PendingPairing>,
    session_handshake: Option<PendingSession>,
    encrypted: Option<EncryptedSession>,
    link: Option<Box<dyn Link>>,
    link_kind: Option<LinkKind>,
    now_ms: u64,
    reconnect_backoff: Backoff,
    reconnect_not_before_ms: Option<u64>,
    reconnect_paused: bool,
    peer: Option<TrustedPeer>,
    peer_device_name: Option<String>,
    video: VideoPipeline,
    video_active: bool,
    video_stale_reported: u64,
    video_decode_errors_reported: u64,
    video_keyframe_requests_reported: u64,
    last_video_feedback_at: Option<u64>,
    active_touch: Option<TouchEvent>,
    error: Option<String>,
    adb_status: Option<String>,
    notifications: VecDeque<HostNotification>,
    next_notification_id: u64,
}

impl HostSession {
    pub fn new(
        identity: KeyPair,
        trust: Box<dyn TrustStore>,
        endpoint: Endpoint,
        now_unix: u64,
    ) -> Result<Self, ProtocolError> {
        let qr_payload = PairingPayload::generate(
            endpoint.address.clone(),
            endpoint.port,
            identity.public(),
            now_unix,
        )?;
        Ok(Self {
            identity,
            trust,
            endpoint,
            state: SessionStateMachine::new(),
            qr_payload,
            pairing: None,
            session_handshake: None,
            encrypted: None,
            link: None,
            link_kind: None,
            now_ms: now_unix.saturating_mul(1000),
            reconnect_backoff: Backoff::new(DEFAULT_RECONNECT_INITIAL, DEFAULT_RECONNECT_MAX),
            reconnect_not_before_ms: None,
            reconnect_paused: false,
            peer: None,
            peer_device_name: None,
            video: VideoPipeline::new(Box::new(select_h264_decoder(|message| {
                eprintln!("OpenMirror: {message}");
            }))),
            video_active: false,
            video_stale_reported: 0,
            video_decode_errors_reported: 0,
            video_keyframe_requests_reported: 0,
            last_video_feedback_at: None,
            active_touch: None,
            error: None,
            adb_status: None,
            notifications: VecDeque::new(),
            next_notification_id: 1,
        })
    }

    pub fn qr_payload(&self) -> &PairingPayload {
        &self.qr_payload
    }

    pub fn identity_public(&self) -> PublicKey {
        self.identity.public()
    }

    pub fn attach_link(&mut self, link: Box<dyn Link>) {
        self.attach_with_kind(LinkKind::Lan, link);
    }

    pub fn attach_usb_link(&mut self, link: Box<dyn Link>) {
        self.attach_with_kind(LinkKind::UsbAoa, link);
    }

    pub fn attach_adb_link(&mut self, link: Box<dyn Link>) {
        self.attach_with_kind(LinkKind::UsbAdb, link);
    }

    fn attach_with_kind(&mut self, kind: LinkKind, link: Box<dyn Link>) {
        if !should_switch_link(self.link_kind, kind) {
            return;
        }
        if let Some(mut old) = self.link.take() {
            self.cancel_active_touch(old.as_mut());
            drop(old);
            let active = self.state.state() != SessionState::Disconnected
                || self.pairing.is_some()
                || self.session_handshake.is_some();
            if active {
                self.handle_failure("Link changed. Reconnecting…".into(), self.now_ms);
            } else {
                self.clear_transient_session();
            }
        }
        self.link = Some(link);
        self.link_kind = Some(kind);
    }

    pub fn has_link(&self) -> bool {
        self.link.is_some()
    }

    pub fn has_lan_link(&self) -> bool {
        self.link.is_some() && self.link_kind == Some(LinkKind::Lan)
    }

    pub fn link_kind(&self) -> Option<LinkKind> {
        self.link_kind
    }

    pub fn reconnect_attempts(&self) -> u32 {
        self.reconnect_backoff.attempts()
    }

    /// True when an outgoing reconnect attempt may start now (always outside Reconnecting).
    pub fn reconnect_due(&self, now_unix: u64) -> bool {
        self.reconnect_due_ms(now_unix.saturating_mul(1000))
    }

    pub fn reconnect_due_ms(&self, now_ms: u64) -> bool {
        if self.state.state() != SessionState::Reconnecting {
            return true;
        }
        self.reconnect_not_before_ms
            .is_none_or(|retry_at| now_ms >= retry_at)
    }

    pub fn set_now_ms(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    /// Manual reconnect from the Host trusted-phone list: reset backoff, resume
    /// USB/ADB attempts, and wait in Reconnecting for the pinned phone to dial in.
    pub fn reconnect_trusted(&mut self, public_key: &PublicKey) -> bool {
        let Some(peer) = self.trust.get(public_key) else {
            return false;
        };
        if matches!(
            self.state.state(),
            SessionState::Connected | SessionState::Pairing | SessionState::Connecting
        ) {
            return false;
        }
        if self
            .state
            .await_reconnect(peer.public_key, self.trust.as_ref())
            .is_err()
        {
            return false;
        }
        self.reset_reconnect_backoff();
        self.reconnect_paused = false;
        self.peer = Some(peer);
        self.peer_device_name = None;
        self.error = None;
        true
    }

    /// End session/Forget pause outgoing USB/ADB reconnect attempts until a new user action.
    pub fn reconnect_paused(&self) -> bool {
        self.reconnect_paused
    }

    pub fn resume_reconnect(&mut self) {
        self.reconnect_paused = false;
    }

    pub fn set_adb_status(&mut self, status: Option<String>) {
        self.adb_status = status;
    }

    pub fn can_send_control(&self) -> bool {
        self.state.can_send_control()
    }

    pub fn video_frame(&self) -> Option<Arc<DecodedFrame>> {
        self.video.current()
    }

    pub fn video_decode_errors(&self) -> u64 {
        self.video.decode_errors()
    }

    pub fn trusted_peers(&self) -> Vec<TrustedPeer> {
        self.trust.list()
    }

    pub fn refresh_qr(&mut self, now_unix: u64) -> Result<(), ProtocolError> {
        self.refresh_qr_ms(now_unix.saturating_mul(1000))
    }

    pub fn refresh_qr_ms(&mut self, now_ms: u64) -> Result<(), ProtocolError> {
        self.now_ms = now_ms;
        self.reconnect_paused = false;
        if self.pairing.is_some() || self.state.state() != SessionState::Disconnected {
            return Err(ProtocolError::InvalidStateTransition);
        }
        self.qr_payload = self.new_qr(now_ms / 1000)?;
        self.error = None;
        Ok(())
    }

    pub fn tick(&mut self, now_unix: u64) {
        self.tick_ms(now_unix.saturating_mul(1000));
    }

    pub fn tick_ms(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        self.notifications
            .retain(|notification| now_ms < notification.expires_at_ms);
        let now_unix = now_ms / 1000;
        let pairing_expired = self
            .pairing
            .as_ref()
            .and_then(|pairing| pairing.expires_at)
            .is_some_and(|expires_at| now_ms >= expires_at.saturating_mul(1000));
        if pairing_expired {
            self.link = None;
            self.link_kind = None;
            self.handle_failure(
                "Pairing expired. Scan the new QR code to try again.".into(),
                now_ms,
            );
            return;
        }
        if self.state.state() == SessionState::Disconnected && self.qr_payload.is_expired(now_unix)
        {
            match self.new_qr(now_unix) {
                Ok(payload) => self.qr_payload = payload,
                Err(err) => self.error = Some(format!("Could not refresh QR: {err}")),
            }
        }
    }

    pub fn snapshot(&self) -> HostSnapshot {
        let status = match self.state.state() {
            SessionState::Disconnected => HostStatus::Disconnected,
            SessionState::Pairing => match &self.pairing {
                Some(pairing) => HostStatus::PairingSas {
                    sas_digits: pairing.sas_digits.clone(),
                    sas_words: pairing.sas_words.clone(),
                    host_confirmed: pairing.host_confirmed,
                },
                None => HostStatus::Disconnected,
            },
            SessionState::Connecting => HostStatus::Connecting,
            SessionState::Connected => HostStatus::Connected,
            SessionState::Reconnecting => HostStatus::Reconnecting,
        };
        let disconnected = status == HostStatus::Disconnected;
        HostSnapshot {
            status,
            qr_json: disconnected
                .then(|| self.qr_payload.encode().ok())
                .flatten(),
            qr_expires_at: disconnected.then_some(self.qr_payload.expires_at),
            peer_name: self
                .peer
                .as_ref()
                .map(|peer| peer.name.clone())
                .filter(|name| !name.is_empty()),
            error: self.error.clone(),
            adb_status: self.adb_status.clone(),
            can_send_control: self.state.can_send_control(),
            link_kind: self.link_kind,
            retry_in_ms: self
                .reconnect_not_before_ms
                .map(|at| at.saturating_sub(self.now_ms)),
            trusted_peers: self.trust.list(),
            notifications: self.notifications.iter().cloned().collect(),
        }
    }

    pub fn dismiss_notification(&mut self, id: u64) -> bool {
        let before = self.notifications.len();
        self.notifications
            .retain(|notification| notification.id != id);
        self.notifications.len() != before
    }

    pub fn poll(&mut self, now_unix: u64, timeout: Duration) {
        self.poll_ms(now_unix.saturating_mul(1000), timeout);
    }

    pub fn poll_ms(&mut self, now_ms: u64, timeout: Duration) {
        self.now_ms = now_ms;
        self.tick_ms(now_ms);
        let Some(mut link) = self.link.take() else {
            return;
        };
        let mut keep_link = true;
        let mut wait = timeout;
        loop {
            match link.recv_frame(wait) {
                Ok(Some(frame)) => {
                    wait = Duration::ZERO;
                    if !self.handle_frame(link.as_mut(), frame, now_ms) {
                        keep_link = false;
                        break;
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    self.cancel_active_touch(link.as_mut());
                    self.link_kind = None;
                    self.handle_link_error(err.to_string(), now_ms);
                    keep_link = false;
                    break;
                }
            }
        }
        if keep_link {
            self.maybe_send_video_feedback(link.as_mut(), now_ms / 1000);
            self.link = Some(link);
        }
    }

    pub fn confirm_sas(&mut self, now_unix: u64) -> Result<(), ProtocolError> {
        self.confirm_sas_ms(now_unix.saturating_mul(1000))
    }

    pub fn confirm_sas_ms(&mut self, now_ms: u64) -> Result<(), ProtocolError> {
        self.now_ms = now_ms;
        let pairing_expired = self
            .pairing
            .as_ref()
            .and_then(|pairing| pairing.expires_at)
            .is_some_and(|expires_at| now_ms >= expires_at.saturating_mul(1000));
        if pairing_expired {
            self.link = None;
            self.link_kind = None;
            self.handle_failure(
                "Pairing expired. Scan the new QR code to try again.".into(),
                now_ms,
            );
            return Err(ProtocolError::PairingExpired);
        }

        let (frame, complete) = {
            let pairing = self
                .pairing
                .as_mut()
                .ok_or(ProtocolError::UnexpectedMessage)?;
            if pairing.host_confirmed {
                return Err(ProtocolError::UnexpectedMessage);
            }
            let confirm = pairing.host.confirm_sas()?;
            pairing.host_confirmed = true;
            let frame = Frame {
                kind: FrameKind::Pairing,
                payload: encode_pairing_message(&PairingMessage::Confirm(confirm))?,
            };
            (frame, pairing.host.is_complete())
        };
        let send_result = match self.link.as_mut() {
            Some(link) => link.send_frame(&frame),
            None => Err(ProtocolError::Io("no active Link".into())),
        };
        if let Err(err) = send_result {
            self.link = None;
            self.link_kind = None;
            self.handle_failure(err.to_string(), now_ms);
            return Err(err);
        }
        if complete {
            let kind = self.link_kind;
            let mut link = match self.link.take() {
                Some(link) => link,
                None => {
                    let err = ProtocolError::Io("no active Link".into());
                    self.link_kind = None;
                    self.handle_failure(err.to_string(), now_ms);
                    return Err(err);
                }
            };
            if let Err(err) = self.complete_pairing(link.as_mut()) {
                self.link_kind = None;
                self.handle_failure(err.to_string(), now_ms);
                return Err(err);
            }
            self.link = Some(link);
            self.link_kind = kind;
        }
        Ok(())
    }

    pub fn reject_sas(&mut self, now_unix: u64) -> Result<(), ProtocolError> {
        self.reject_sas_ms(now_unix.saturating_mul(1000))
    }

    pub fn reject_sas_ms(&mut self, now_ms: u64) -> Result<(), ProtocolError> {
        self.now_ms = now_ms;
        if self.pairing.is_none() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        self.link = None;
        self.handle_failure("Pairing rejected. Nothing was saved.".into(), now_ms);
        Ok(())
    }

    pub fn send_control(
        &mut self,
        event: ControlEvent,
        now_unix: u64,
    ) -> Result<(), ProtocolError> {
        self.send_control_ms(event, now_unix.saturating_mul(1000))
    }

    pub fn send_control_ms(
        &mut self,
        event: ControlEvent,
        now_ms: u64,
    ) -> Result<(), ProtocolError> {
        self.now_ms = now_ms;
        if !self.state.can_send_control() {
            return Err(ProtocolError::InvalidStateTransition);
        }
        let frame = Frame {
            kind: FrameKind::Control,
            payload: encode_control(&event)?,
        };
        let sealed = {
            let session = self
                .encrypted
                .as_mut()
                .ok_or(ProtocolError::InvalidStateTransition)?;
            session.seal(&frame)?
        };
        let send_result = match self.link.as_mut() {
            Some(link) => link.send_frame(&sealed),
            None => Err(ProtocolError::Io("no active Link".into())),
        };
        if let Err(err) = send_result {
            self.link = None;
            self.link_kind = None;
            self.handle_failure(err.to_string(), now_ms);
            return Err(err);
        }
        self.track_touch(&event);
        Ok(())
    }

    /// End the current session locally, keep Trust, and cancel reconnect scheduling.
    pub fn end_session(&mut self, now_unix: u64) {
        self.end_session_ms(now_unix.saturating_mul(1000));
    }

    pub fn end_session_ms(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        if let Some(mut link) = self.link.take() {
            self.cancel_active_touch(link.as_mut());
        }
        self.link_kind = None;
        self.clear_transient_session();
        self.pairing = None;
        self.peer = None;
        self.peer_device_name = None;
        self.state.disconnect();
        self.reset_reconnect_backoff();
        self.reconnect_paused = true;
        self.error = None;
        if let Ok(payload) = self.new_qr(now_ms / 1000) {
            self.qr_payload = payload;
        }
    }

    /// Remove a pinned peer immediately, notify it if connected, tear down its session,
    /// and stop reconnect state. The local Trust store is persisted before any remote
    /// notification or teardown so a save failure keeps the session and pin intact.
    pub fn forget_trust(&mut self, public_key: &PublicKey) -> Result<bool, ProtocolError> {
        self.forget_trust_internal(public_key, true)
    }

    fn forget_trust_internal(
        &mut self,
        public_key: &PublicKey,
        notify_remote: bool,
    ) -> Result<bool, ProtocolError> {
        let removed = match self.trust.forget(public_key) {
            Ok(removed) => removed,
            Err(err) => {
                self.error = Some(err.to_string());
                return Err(err);
            }
        };
        let active_peer = self
            .peer
            .as_ref()
            .is_some_and(|peer| &peer.public_key == public_key);
        let pairing_peer = self
            .pairing
            .as_ref()
            .and_then(|pairing| pairing.host.peer_identity())
            .is_some_and(|peer| &peer == public_key);
        if removed && notify_remote && active_peer && self.state.state() == SessionState::Connected
        {
            self.send_trust_revoke();
        }
        if removed {
            self.reconnect_paused = true;
        }
        if active_peer || pairing_peer {
            if let Some(mut link) = self.link.take() {
                self.cancel_active_touch(link.as_mut());
            }
            self.link_kind = None;
            self.reset_reconnect_backoff();
            self.clear_transient_session();
            self.pairing = None;
            self.peer = None;
            self.peer_device_name = None;
            self.state.disconnect();
            self.error = None;
            if let Ok(payload) = self.new_qr(self.now_ms / 1000) {
                self.qr_payload = payload;
            }
        } else if removed && self.state.state() == SessionState::Disconnected {
            self.reset_reconnect_backoff();
            if let Ok(payload) = self.new_qr(self.now_ms / 1000) {
                self.qr_payload = payload;
            }
        }
        Ok(removed)
    }

    fn send_trust_revoke(&mut self) {
        let Some(session) = self.encrypted.as_mut() else {
            return;
        };
        let frame = Frame {
            kind: FrameKind::TrustRevoke,
            payload: encode_trust_revoke(),
        };
        let Ok(sealed) = session.seal(&frame) else {
            return;
        };
        if let Some(link) = self.link.as_mut() {
            let _ = link.send_frame(&sealed);
        }
    }

    pub fn forget_current_trust(&mut self) -> Result<bool, ProtocolError> {
        let Some(peer) = self.peer.clone() else {
            return Ok(false);
        };
        self.forget_trust(&peer.public_key)
    }

    fn clear_transient_session(&mut self) {
        self.active_touch = None;
        self.encrypted = None;
        self.session_handshake = None;
        self.notifications.clear();
        self.clear_video_state();
    }

    fn reset_reconnect_backoff(&mut self) {
        self.reconnect_backoff.reset();
        self.reconnect_not_before_ms = None;
    }

    fn schedule_reconnect_backoff(&mut self, now_ms: u64) {
        let delay = self.reconnect_backoff.next_delay();
        let delay_ms = delay.as_millis() as u64;
        self.reconnect_not_before_ms = Some(now_ms.saturating_add(delay_ms));
    }

    fn track_touch(&mut self, event: &ControlEvent) {
        let ControlEvent::Touch(touch) = event else {
            return;
        };
        match touch.action {
            TouchAction::Down => self.active_touch = Some(touch.clone()),
            TouchAction::Move => {
                if let Some(active) = self.active_touch.as_mut() {
                    if active.pointer_id == touch.pointer_id {
                        active.x = touch.x;
                        active.y = touch.y;
                    }
                }
            }
            TouchAction::Up | TouchAction::Cancel => {
                if self
                    .active_touch
                    .as_ref()
                    .is_some_and(|active| active.pointer_id == touch.pointer_id)
                {
                    self.active_touch = None;
                }
            }
        }
    }

    /// Best-effort Touch Cancel before tearing down a still-writable link.
    fn cancel_active_touch(&mut self, link: &mut dyn Link) {
        let Some(mut touch) = self.active_touch.take() else {
            return;
        };
        touch.action = TouchAction::Cancel;
        let Ok(payload) = encode_control(&ControlEvent::Touch(touch)) else {
            return;
        };
        let Some(session) = self.encrypted.as_mut() else {
            return;
        };
        let frame = Frame {
            kind: FrameKind::Control,
            payload,
        };
        if let Ok(sealed) = session.seal(&frame) {
            let _ = link.send_frame(&sealed);
        }
    }

    fn clear_video_state(&mut self) {
        self.video.clear();
        self.video_active = false;
        self.video_stale_reported = 0;
        self.video_decode_errors_reported = 0;
        self.video_keyframe_requests_reported = 0;
        self.last_video_feedback_at = None;
    }

    /// Emits encrypted VideoFeedback on drops, decode errors, or keyframe recovery requests,
    /// and once per second while video flows, so the Companion AIMD controller can recover.
    fn maybe_send_video_feedback(&mut self, link: &mut dyn Link, now_unix: u64) {
        if self.state.state() != SessionState::Connected || !self.video_active {
            return;
        }
        let stale = self.video.stale_dropped();
        let errors = self.video.decode_errors();
        let requests = self.video.keyframe_requests();
        let dropped_delta = stale.saturating_sub(self.video_stale_reported);
        let error_delta = errors.saturating_sub(self.video_decode_errors_reported);
        let request_delta = requests.saturating_sub(self.video_keyframe_requests_reported);
        if self.last_video_feedback_at.is_none() {
            self.last_video_feedback_at = Some(now_unix);
        }
        if dropped_delta == 0 && error_delta == 0 && request_delta == 0 {
            let last = self.last_video_feedback_at.unwrap_or(now_unix);
            if now_unix < last.saturating_add(1) {
                return;
            }
        }
        let feedback = VideoFeedback {
            pressure: dropped_delta > 0 || error_delta > 0 || request_delta > 0,
            dropped_frames: dropped_delta.min(u64::from(u32::MAX)) as u32,
            decode_errors: error_delta.min(u64::from(u32::MAX)) as u32,
        };
        let frame = Frame {
            kind: FrameKind::VideoFeedback,
            payload: encode_video_feedback(&feedback),
        };
        let sealed = match self.encrypted.as_mut() {
            Some(session) => match session.seal(&frame) {
                Ok(sealed) => sealed,
                Err(_) => return,
            },
            None => return,
        };
        if link.send_frame(&sealed).is_ok() {
            self.video_stale_reported = stale;
            self.video_decode_errors_reported = errors;
            self.video_keyframe_requests_reported = requests;
            self.last_video_feedback_at = Some(now_unix);
        }
    }

    fn new_qr(&self, now_unix: u64) -> Result<PairingPayload, ProtocolError> {
        PairingPayload::generate(
            self.endpoint.address.clone(),
            self.endpoint.port,
            self.identity.public(),
            now_unix,
        )
    }

    fn handle_frame(&mut self, link: &mut dyn Link, frame: Frame, now_ms: u64) -> bool {
        let is_pinned_reconnect_hello = frame.kind == FrameKind::Handshake
            && self.state.state() == SessionState::Reconnecting
            && self.session_handshake.is_none();
        let result = match frame.kind {
            FrameKind::Pairing => self
                .handle_pairing_frame(link, frame.payload, now_ms)
                .map(|_| true),
            FrameKind::Handshake => self
                .handle_handshake_frame(link, frame.payload)
                .map(|_| true),
            _ => self.handle_encrypted_frame(frame, now_ms),
        };
        match result {
            Ok(keep_link) => keep_link,
            // Reject an unrelated trusted peer without clobbering the selected reconnect state.
            Err(ProtocolError::PeerKeyMismatch) if is_pinned_reconnect_hello => {
                self.link_kind = None;
                false
            }
            Err(err) => {
                self.cancel_active_touch(link);
                self.handle_failure(err.to_string(), now_ms);
                false
            }
        }
    }

    fn handle_link_error(&mut self, message: String, now_ms: u64) {
        let active = self.state.state() != SessionState::Disconnected
            || self.pairing.is_some()
            || self.session_handshake.is_some();
        if active {
            self.handle_failure(message, now_ms);
        }
    }

    fn handle_failure(&mut self, message: String, now_ms: u64) {
        self.active_touch = None;
        self.notifications.clear();
        self.link_kind = None;
        if self.state.state() == SessionState::Pairing || self.pairing.is_some() {
            self.pairing = None;
            self.session_handshake = None;
            self.encrypted = None;
            self.clear_video_state();
            self.peer = None;
            self.peer_device_name = None;
            self.reset_reconnect_backoff();
            let _ = self.state.pairing_failed();
            if let Ok(payload) = self.new_qr(now_ms / 1000) {
                self.qr_payload = payload;
            }
            self.error = Some(message);
            return;
        }
        match self.state.state() {
            SessionState::Connected => {
                self.encrypted = None;
                self.session_handshake = None;
                self.clear_video_state();
                self.state.connection_lost();
                self.schedule_reconnect_backoff(now_ms);
                self.error = Some(message);
            }
            SessionState::Connecting => {
                self.encrypted = None;
                self.session_handshake = None;
                self.clear_video_state();
                let _ = self.state.connect_failed();
                if self.state.state() == SessionState::Reconnecting {
                    self.schedule_reconnect_backoff(now_ms);
                } else {
                    self.reset_reconnect_backoff();
                }
                self.error = Some(message);
            }
            SessionState::Reconnecting => {
                self.encrypted = None;
                self.session_handshake = None;
                self.clear_video_state();
                let _ = self.state.connect_failed();
                if self.state.state() == SessionState::Reconnecting {
                    self.schedule_reconnect_backoff(now_ms);
                } else {
                    self.reset_reconnect_backoff();
                }
                self.error = Some(message);
            }
            SessionState::Disconnected => {
                self.pairing = None;
                self.session_handshake = None;
                self.encrypted = None;
                self.clear_video_state();
                self.peer = None;
                self.peer_device_name = None;
                self.reset_reconnect_backoff();
                if let Ok(payload) = self.new_qr(now_ms / 1000) {
                    self.qr_payload = payload;
                }
                self.error = Some(message);
            }
            SessionState::Pairing => unreachable!(),
        }
    }

    fn handle_pairing_frame(
        &mut self,
        link: &mut dyn Link,
        payload: Vec<u8>,
        now_ms: u64,
    ) -> Result<(), ProtocolError> {
        match decode_pairing_message(&payload)? {
            PairingMessage::Hello(hello) => self.handle_pairing_hello(link, hello, now_ms),
            PairingMessage::Confirm(confirm) => self.handle_pairing_confirm(link, confirm, now_ms),
            PairingMessage::Response(_) => Err(ProtocolError::UnexpectedMessage),
        }
    }

    fn handle_pairing_hello(
        &mut self,
        link: &mut dyn Link,
        hello: PairingHello,
        now_ms: u64,
    ) -> Result<(), ProtocolError> {
        if self.pairing.is_some() || self.state.state() != SessionState::Disconnected {
            return Err(ProtocolError::UnexpectedMessage);
        }
        self.peer_device_name = hello.device_name.clone();
        let (mut host, expires_at) = if self.link_kind == Some(LinkKind::UsbAoa) {
            // USB pairing is authenticated by the in-person SAS, not a QR token.
            (PairingHost::new_usb(self.identity.clone())?, None)
        } else {
            (
                PairingHost::new(self.identity.clone(), self.qr_payload.clone())?,
                Some(self.qr_payload.expires_at),
            )
        };
        let response = host.handle_hello(&hello, now_ms / 1000)?;
        let sas_digits = host.sas_digits()?;
        let sas_words = host.sas()?;
        let frame = Frame {
            kind: FrameKind::Pairing,
            payload: encode_pairing_message(&PairingMessage::Response(response))?,
        };
        self.state.begin_pairing()?;
        link.send_frame(&frame)?;
        self.pairing = Some(PendingPairing {
            host,
            expires_at,
            sas_digits,
            sas_words,
            host_confirmed: false,
        });
        self.error = None;
        Ok(())
    }

    fn handle_pairing_confirm(
        &mut self,
        link: &mut dyn Link,
        confirm: PairingConfirm,
        now_ms: u64,
    ) -> Result<(), ProtocolError> {
        let complete = {
            let pairing = self
                .pairing
                .as_mut()
                .ok_or(ProtocolError::UnexpectedMessage)?;
            if pairing
                .expires_at
                .is_some_and(|expires_at| now_ms >= expires_at.saturating_mul(1000))
            {
                return Err(ProtocolError::PairingExpired);
            }
            pairing.host.handle_confirm(&confirm)?;
            pairing.host_confirmed && pairing.host.is_complete()
        };
        if complete {
            self.complete_pairing(link)?;
        }
        Ok(())
    }

    /// Persist Trust before announcing Capability so a Trust write failure cannot leave
    /// the Companion trusted while the Host rolls back.
    fn complete_pairing(&mut self, link: &mut dyn Link) -> Result<(), ProtocolError> {
        if self.state.state() != SessionState::Pairing {
            return Err(ProtocolError::InvalidStateTransition);
        }
        let pairing = self
            .pairing
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        let mut peer = pairing
            .host
            .trusted_peer()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        let keys = pairing.host.session_keys()?;
        if let Some(name) = self
            .peer_device_name
            .take()
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
        {
            peer.name = name;
        }
        if peer.name.is_empty() {
            peer.name = DEFAULT_PEER_NAME.into();
        }
        let mut encrypted = EncryptedSession::new(keys, Role::Host);
        let capability = Frame {
            kind: FrameKind::Capability,
            payload: encode_video_capability(&VideoCapability::host_h264_v1())?,
        };
        let sealed = encrypted.seal(&capability)?;
        let previous_trust = self.trust.get(&peer.public_key);
        self.trust.add(peer.clone())?;
        if let Err(send_error) = link.send_frame(&sealed) {
            let rollback = match previous_trust {
                Some(previous) => self.trust.add(previous),
                None => self.trust.remove(&peer.public_key).map(|_| ()),
            };
            return match rollback {
                Ok(()) => Err(send_error),
                Err(rollback_error) => Err(ProtocolError::Io(format!(
                    "{send_error}; Trust rollback failed: {rollback_error}"
                ))),
            };
        }
        self.pairing = None;
        self.state.pairing_succeeded(peer.public_key)?;
        self.peer = Some(peer);
        self.encrypted = Some(encrypted);
        self.clear_video_state();
        self.notifications.clear();
        self.error = None;
        self.reset_reconnect_backoff();
        self.reconnect_paused = false;
        Ok(())
    }

    fn handle_handshake_frame(
        &mut self,
        link: &mut dyn Link,
        payload: Vec<u8>,
    ) -> Result<(), ProtocolError> {
        match decode_session_handshake(&payload)? {
            SessionHandshakeMessage::Hello(hello) => self.handle_session_hello(link, hello),
            SessionHandshakeMessage::Confirm(confirm) => self.handle_session_confirm(link, confirm),
            SessionHandshakeMessage::Response(_) => Err(ProtocolError::UnexpectedMessage),
        }
    }

    fn handle_session_hello(
        &mut self,
        link: &mut dyn Link,
        hello: SessionHello,
    ) -> Result<(), ProtocolError> {
        if self.pairing.is_some() || self.session_handshake.is_some() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if !matches!(
            self.state.state(),
            SessionState::Disconnected | SessionState::Reconnecting
        ) {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if self.state.state() == SessionState::Reconnecting {
            if let Some(pinned) = self.state.peer() {
                if hello.identity_public_key != pinned {
                    return Err(ProtocolError::PeerKeyMismatch);
                }
            }
        }
        let mut responder = SessionResponder::new(self.identity.clone(), Role::Host);
        let response = responder.handle_hello(&hello, self.trust.as_ref())?;
        let peer = responder
            .peer()
            .cloned()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        let device_name = hello
            .device_name
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty());
        self.state
            .begin_connect(peer.public_key, self.trust.as_ref())?;
        self.peer = Some(peer);
        let response_frame = Frame {
            kind: FrameKind::Handshake,
            payload: encode_session_handshake(&SessionHandshakeMessage::Response(response))?,
        };
        let confirm = responder.confirm()?;
        let confirm_frame = Frame {
            kind: FrameKind::Handshake,
            payload: encode_session_handshake(&SessionHandshakeMessage::Confirm(confirm))?,
        };
        link.send_frame(&response_frame)?;
        link.send_frame(&confirm_frame)?;
        self.session_handshake = Some(PendingSession {
            responder,
            device_name,
        });
        self.error = None;
        Ok(())
    }

    fn handle_session_confirm(
        &mut self,
        link: &mut dyn Link,
        confirm: openmirror_core::session::SessionConfirm,
    ) -> Result<(), ProtocolError> {
        let complete = {
            let pending = self
                .session_handshake
                .as_mut()
                .ok_or(ProtocolError::UnexpectedMessage)?;
            pending.responder.handle_confirm(&confirm)?;
            pending.responder.is_complete()
        };
        if complete {
            let pending = self
                .session_handshake
                .take()
                .ok_or(ProtocolError::HandshakeIncomplete)?;
            if let Some(name) = pending.device_name {
                if let Some(peer) = self.peer.as_ref() {
                    if peer.name != name {
                        let mut updated = peer.clone();
                        updated.name = name;
                        self.trust.add(updated.clone())?;
                        self.peer = Some(updated);
                    }
                }
            }
            let keys = pending.responder.session_keys()?;
            self.state.connected()?;
            self.encrypted = Some(EncryptedSession::new(keys, Role::Host));
            self.clear_video_state();
            self.notifications.clear();
            self.error = None;
            let sealed = self.seal_capability()?;
            link.send_frame(&sealed)?;
            self.reset_reconnect_backoff();
            self.reconnect_paused = false;
        }
        Ok(())
    }

    fn seal_capability(&mut self) -> Result<Frame, ProtocolError> {
        let frame = Frame {
            kind: FrameKind::Capability,
            payload: encode_video_capability(&VideoCapability::host_h264_v1())?,
        };
        let session = self
            .encrypted
            .as_mut()
            .ok_or(ProtocolError::InvalidStateTransition)?;
        session.seal(&frame)
    }

    fn handle_encrypted_frame(&mut self, frame: Frame, now_ms: u64) -> Result<bool, ProtocolError> {
        if self.state.state() != SessionState::Connected {
            return Err(ProtocolError::InvalidStateTransition);
        }
        let session = self
            .encrypted
            .as_mut()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        let opened = session.open(&frame)?;
        match opened.kind {
            FrameKind::Video => {
                self.video_active = true;
                let _ = self.video.offer_bytes(&opened.payload);
            }
            FrameKind::Heartbeat | FrameKind::Control | FrameKind::ControlAck => {}
            FrameKind::Notification => {
                // Malformed/unknown-version payloads are rejected without dropping the session.
                if let Ok(payload) = decode_notification(&opened.payload) {
                    if self.notifications.len() >= MAX_NOTIFICATION_BANNERS {
                        self.notifications.pop_front();
                    }
                    self.notifications.push_back(HostNotification {
                        id: self.next_notification_id,
                        app_label: payload.app_label,
                        title: payload.title,
                        text: payload.text,
                        expires_at_ms: now_ms.saturating_add(NOTIFICATION_BANNER_DURATION_MS),
                    });
                    self.next_notification_id = self.next_notification_id.wrapping_add(1);
                }
            }
            FrameKind::TrustRevoke => {
                decode_trust_revoke(&opened.payload)?;
                let peer = self
                    .peer
                    .clone()
                    .ok_or(ProtocolError::InvalidStateTransition)?;
                self.forget_trust_internal(&peer.public_key, false)?;
                return Ok(false);
            }
            FrameKind::Pairing
            | FrameKind::Handshake
            | FrameKind::Capability
            | FrameKind::VideoFeedback => {
                return Err(ProtocolError::UnexpectedMessage);
            }
        }
        Ok(true)
    }
}
