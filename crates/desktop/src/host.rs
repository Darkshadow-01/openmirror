//! Host Pairing, Trust, reconnect, and session state over an injected Link seam.

use std::sync::Arc;
use std::time::Duration;

use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::error::ProtocolError;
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
    encode_control, ControlEvent, Frame, FrameKind, TouchAction, TouchEvent,
};

pub use crate::link::Link;
use crate::video::{select_h264_decoder, DecodedFrame, VideoPipeline};

const DEFAULT_PEER_NAME: &str = "Android phone";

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
    link_is_usb: bool,
    peer: Option<TrustedPeer>,
    peer_device_name: Option<String>,
    video: VideoPipeline,
    video_active: bool,
    video_stale_reported: u64,
    video_decode_errors_reported: u64,
    last_video_feedback_at: Option<u64>,
    active_touch: Option<TouchEvent>,
    error: Option<String>,
    adb_status: Option<String>,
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
            link_is_usb: false,
            peer: None,
            peer_device_name: None,
            video: VideoPipeline::new(Box::new(select_h264_decoder(|message| {
                eprintln!("OpenMirror: {message}");
            }))),
            video_active: false,
            video_stale_reported: 0,
            video_decode_errors_reported: 0,
            last_video_feedback_at: None,
            active_touch: None,
            error: None,
            adb_status: None,
        })
    }

    pub fn qr_payload(&self) -> &PairingPayload {
        &self.qr_payload
    }

    pub fn identity_public(&self) -> PublicKey {
        self.identity.public()
    }

    pub fn attach_link(&mut self, link: Box<dyn Link>) {
        self.link = Some(link);
        self.link_is_usb = false;
    }

    pub fn attach_usb_link(&mut self, link: Box<dyn Link>) {
        self.link = Some(link);
        self.link_is_usb = true;
    }

    pub fn has_link(&self) -> bool {
        self.link.is_some()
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
        if self.pairing.is_some() || self.state.state() != SessionState::Disconnected {
            return Err(ProtocolError::InvalidStateTransition);
        }
        self.qr_payload = self.new_qr(now_unix)?;
        self.error = None;
        Ok(())
    }

    pub fn tick(&mut self, now_unix: u64) {
        let pairing_expired = self
            .pairing
            .as_ref()
            .and_then(|pairing| pairing.expires_at)
            .is_some_and(|expires_at| now_unix >= expires_at);
        if pairing_expired {
            self.link = None;
            self.handle_failure(
                "Pairing expired. Scan the new code to try again.".into(),
                now_unix,
            );
            return;
        }
        if self.state.state() == SessionState::Disconnected && self.qr_payload.is_expired(now_unix)
        {
            if let Ok(payload) = self.new_qr(now_unix) {
                self.qr_payload = payload;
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
        }
    }

    pub fn poll(&mut self, now_unix: u64, timeout: Duration) {
        self.tick(now_unix);
        let Some(mut link) = self.link.take() else {
            return;
        };
        let mut keep_link = true;
        let mut wait = timeout;
        loop {
            match link.recv_frame(wait) {
                Ok(Some(frame)) => {
                    wait = Duration::ZERO;
                    if !self.handle_frame(link.as_mut(), frame, now_unix) {
                        keep_link = false;
                        break;
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    self.cancel_active_touch(link.as_mut());
                    self.handle_link_error(err.to_string(), now_unix);
                    keep_link = false;
                    break;
                }
            }
        }
        if keep_link {
            // Decode only the newest frame queued during this poll; stale ones were dropped.
            self.video.decode_pending();
            self.maybe_send_video_feedback(link.as_mut(), now_unix);
            self.link = Some(link);
        }
    }

    pub fn confirm_sas(&mut self, now_unix: u64) -> Result<(), ProtocolError> {
        let pairing_expired = self
            .pairing
            .as_ref()
            .and_then(|pairing| pairing.expires_at)
            .is_some_and(|expires_at| now_unix >= expires_at);
        if pairing_expired {
            self.link = None;
            self.handle_failure(
                "Pairing expired. Scan the new code to try again.".into(),
                now_unix,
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
            None => Err(ProtocolError::Io("no active link".into())),
        };
        if let Err(err) = send_result {
            self.link = None;
            self.handle_failure(err.to_string(), now_unix);
            return Err(err);
        }
        if complete {
            if let Err(err) = self.finish_pairing() {
                self.link = None;
                self.handle_failure(err.to_string(), now_unix);
                return Err(err);
            }
            if let Err(err) = self.send_capability_via_link() {
                self.link = None;
                self.handle_failure(err.to_string(), now_unix);
                return Err(err);
            }
        }
        Ok(())
    }

    pub fn send_control(
        &mut self,
        event: ControlEvent,
        now_unix: u64,
    ) -> Result<(), ProtocolError> {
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
            None => Err(ProtocolError::Io("no active link".into())),
        };
        if let Err(err) = send_result {
            self.link = None;
            self.handle_failure(err.to_string(), now_unix);
            return Err(err);
        }
        self.track_touch(&event);
        Ok(())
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
        self.last_video_feedback_at = None;
    }

    /// Emits encrypted VideoFeedback on stale-frame drops/decode errors and once per second
    /// while video is flowing, so the Companion AIMD controller can back off and recover.
    fn maybe_send_video_feedback(&mut self, link: &mut dyn Link, now_unix: u64) {
        if self.state.state() != SessionState::Connected || !self.video_active {
            return;
        }
        let stale = self.video.stale_dropped();
        let errors = self.video.decode_errors();
        let dropped_delta = stale.saturating_sub(self.video_stale_reported);
        let error_delta = errors.saturating_sub(self.video_decode_errors_reported);
        if self.last_video_feedback_at.is_none() {
            self.last_video_feedback_at = Some(now_unix);
        }
        if dropped_delta == 0 && error_delta == 0 {
            let last = self.last_video_feedback_at.unwrap_or(now_unix);
            if now_unix < last.saturating_add(1) {
                return;
            }
        }
        let feedback = VideoFeedback {
            pressure: dropped_delta > 0 || error_delta > 0,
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

    fn handle_frame(&mut self, link: &mut dyn Link, frame: Frame, now_unix: u64) -> bool {
        let result = match frame.kind {
            FrameKind::Pairing => self.handle_pairing_frame(link, frame.payload, now_unix),
            FrameKind::Handshake => self.handle_handshake_frame(link, frame.payload),
            _ => self.handle_encrypted_frame(frame),
        };
        match result {
            Ok(()) => true,
            Err(err) => {
                self.cancel_active_touch(link);
                self.handle_failure(err.to_string(), now_unix);
                false
            }
        }
    }

    fn handle_link_error(&mut self, message: String, now_unix: u64) {
        let active = self.state.state() == SessionState::Connected
            || self.pairing.is_some()
            || self.session_handshake.is_some();
        if active {
            self.handle_failure(message, now_unix);
        }
    }

    fn handle_failure(&mut self, message: String, now_unix: u64) {
        self.active_touch = None;
        if self.state.state() == SessionState::Pairing || self.pairing.is_some() {
            self.pairing = None;
            self.session_handshake = None;
            self.encrypted = None;
            self.clear_video_state();
            self.peer = None;
            self.peer_device_name = None;
            let _ = self.state.pairing_failed();
            if let Ok(payload) = self.new_qr(now_unix) {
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
                self.error = Some(message);
            }
            SessionState::Connecting => {
                self.encrypted = None;
                self.session_handshake = None;
                self.clear_video_state();
                let _ = self.state.connect_failed();
                self.error = Some(message);
            }
            SessionState::Reconnecting => {
                self.encrypted = None;
                self.session_handshake = None;
                self.clear_video_state();
                let _ = self.state.connect_failed();
                self.error = Some(message);
            }
            SessionState::Disconnected => {
                self.pairing = None;
                self.session_handshake = None;
                self.encrypted = None;
                self.clear_video_state();
                self.error = Some(message);
            }
            SessionState::Pairing => unreachable!(),
        }
    }

    fn handle_pairing_frame(
        &mut self,
        link: &mut dyn Link,
        payload: Vec<u8>,
        now_unix: u64,
    ) -> Result<(), ProtocolError> {
        match decode_pairing_message(&payload)? {
            PairingMessage::Hello(hello) => self.handle_pairing_hello(link, hello, now_unix),
            PairingMessage::Confirm(confirm) => {
                self.handle_pairing_confirm(link, confirm, now_unix)
            }
            PairingMessage::Response(_) => Err(ProtocolError::UnexpectedMessage),
        }
    }

    fn handle_pairing_hello(
        &mut self,
        link: &mut dyn Link,
        hello: PairingHello,
        now_unix: u64,
    ) -> Result<(), ProtocolError> {
        if self.pairing.is_some() || self.state.state() != SessionState::Disconnected {
            return Err(ProtocolError::UnexpectedMessage);
        }
        self.peer_device_name = hello.device_name.clone();
        let (mut host, expires_at) = if self.link_is_usb {
            // USB pairing is authenticated by the in-person SAS, not a QR token.
            (PairingHost::new_usb(self.identity.clone())?, None)
        } else {
            (
                PairingHost::new(self.identity.clone(), self.qr_payload.clone())?,
                Some(self.qr_payload.expires_at),
            )
        };
        let response = host.handle_hello(&hello, now_unix)?;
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
        now_unix: u64,
    ) -> Result<(), ProtocolError> {
        let complete = {
            let pairing = self
                .pairing
                .as_mut()
                .ok_or(ProtocolError::UnexpectedMessage)?;
            if pairing
                .expires_at
                .is_some_and(|expires_at| now_unix >= expires_at)
            {
                return Err(ProtocolError::PairingExpired);
            }
            pairing.host.handle_confirm(&confirm)?;
            pairing.host_confirmed && pairing.host.is_complete()
        };
        if complete {
            self.finish_pairing()?;
            let sealed = self.seal_capability()?;
            link.send_frame(&sealed)?;
        }
        Ok(())
    }

    fn finish_pairing(&mut self) -> Result<(), ProtocolError> {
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
        self.trust.add(peer.clone())?;
        self.pairing = None;
        self.state.pairing_succeeded(peer.public_key)?;
        self.peer = Some(peer);
        self.encrypted = Some(EncryptedSession::new(keys, Role::Host));
        self.clear_video_state();
        self.error = None;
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
        let mut responder = SessionResponder::new(self.identity.clone(), Role::Host);
        let response = responder.handle_hello(&hello, self.trust.as_ref())?;
        let mut peer = responder
            .peer()
            .cloned()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        if let Some(name) = hello
            .device_name
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
        {
            if peer.name != name {
                peer.name = name;
                let _ = self.trust.add(peer.clone());
            }
        }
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
        self.session_handshake = Some(PendingSession { responder });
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
            let keys = pending.responder.session_keys()?;
            self.state.connected()?;
            self.encrypted = Some(EncryptedSession::new(keys, Role::Host));
            self.clear_video_state();
            self.error = None;
            let sealed = self.seal_capability()?;
            link.send_frame(&sealed)?;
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

    fn send_capability_via_link(&mut self) -> Result<(), ProtocolError> {
        let sealed = self.seal_capability()?;
        let link = self
            .link
            .as_mut()
            .ok_or(ProtocolError::Io("no active link".into()))?;
        link.send_frame(&sealed)
    }

    fn handle_encrypted_frame(&mut self, frame: Frame) -> Result<(), ProtocolError> {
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
            FrameKind::Pairing
            | FrameKind::Handshake
            | FrameKind::Capability
            | FrameKind::VideoFeedback => {
                return Err(ProtocolError::UnexpectedMessage);
            }
        }
        Ok(())
    }
}
