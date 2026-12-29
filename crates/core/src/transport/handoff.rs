// Phase 2d (#66): USB <-> LAN handoff state machine (PHASE_2 §2).
//
//   idle -> usb_active -> (USB unplugged + LAN reachable) -> lan_fallback
//   lan_fallback -> (USB plugged, SAS/key match) -> promoting_usb -> usb_active
//
// The active session id is fixed at construction and never changes. Every
// transition that establishes a new transport leg requires fresh ephemeral
// keys (`rekey`, `key_epoch` increments); falling back to a still-live LAN leg
// keeps the same leg. A failed USB promotion returns to `lan_fallback` rather
// than dropping the mirror window.
//
// Payload frames stay AEAD-sealed on data channels (plaintext rejection lives
// at the framing type boundary in `transport::quic::framing`); the handoff ack
// is the stream-0 control frame `0x10` defined in `protocol::continuity`.

use thiserror::Error;

use crate::protocol::continuity::{HandoffAck, HandoffTransport};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffState {
    Idle,
    UsbActive,
    LanFallback,
    PromotingUsb,
}

impl HandoffState {
    /// UI contract spelling for `transport:handoff`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::UsbActive => "usb_active",
            Self::LanFallback => "lan_fallback",
            Self::PromotingUsb => "promoting_usb",
        }
    }

    /// Transport carrying the mirror in this state (`None` = nothing live).
    pub const fn transport(self) -> Option<HandoffTransport> {
        match self {
            Self::UsbActive => Some(HandoffTransport::Usb),
            Self::LanFallback => Some(HandoffTransport::Lan),
            Self::Idle | Self::PromotingUsb => None,
        }
    }
}

/// One accepted transition. `rekey` means the new leg must negotiate a fresh
/// ephemeral key exchange before it carries payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandoffTransition {
    pub from: HandoffState,
    pub to: HandoffState,
    pub session_id: u64,
    pub key_epoch: u64,
    pub rekey: bool,
}

impl HandoffTransition {
    pub const fn transport(&self) -> Option<HandoffTransport> {
        self.to.transport()
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum HandoffError {
    #[error("handoff ack session {got} does not match active session {expected}")]
    SessionMismatch { expected: u64, got: u64 },
    #[error("invalid handoff ack: {0}")]
    InvalidAck(String),
}

pub struct HandoffMachine {
    session_id: u64,
    state: HandoffState,
    key_epoch: u64,
}

impl HandoffMachine {
    pub const fn new(session_id: u64) -> Self {
        Self {
            session_id,
            state: HandoffState::Idle,
            key_epoch: 0,
        }
    }

    pub const fn session_id(&self) -> u64 {
        self.session_id
    }

    pub const fn state(&self) -> HandoffState {
        self.state
    }

    pub const fn key_epoch(&self) -> u64 {
        self.key_epoch
    }

    fn transition(&mut self, to: HandoffState, rekey: bool) -> Option<HandoffTransition> {
        let from = self.state;
        if from == to {
            return None;
        }
        self.state = to;
        if rekey {
            self.key_epoch += 1;
        }
        Some(HandoffTransition {
            from,
            to,
            session_id: self.session_id,
            key_epoch: self.key_epoch,
            rekey,
        })
    }

    /// USB device attached. `idle` -> `usb_active` (fresh leg); a live LAN
    /// fallback probes USB first (`promoting_usb`).
    pub fn usb_connected(&mut self) -> Option<HandoffTransition> {
        match self.state {
            HandoffState::Idle => self.transition(HandoffState::UsbActive, true),
            HandoffState::LanFallback => self.transition(HandoffState::PromotingUsb, true),
            _ => None,
        }
    }

    /// USB link lost. A reachable LAN leg takes over (`lan_fallback`, fresh
    /// leg); otherwise the machine goes idle. Valid while USB is active or
    /// mid-promotion.
    pub fn usb_lost(&mut self, lan_reachable: bool) -> Option<HandoffTransition> {
        match self.state {
            HandoffState::UsbActive | HandoffState::PromotingUsb => {
                if lan_reachable {
                    self.transition(HandoffState::LanFallback, true)
                } else {
                    self.transition(HandoffState::Idle, false)
                }
            }
            _ => None,
        }
    }

    /// USB promotion finished. `trusted` = key/SAS match; a mismatch (or any
    /// failure) keeps the still-live LAN leg instead of dropping the mirror.
    pub fn promoted(&mut self, trusted: bool) -> Option<HandoffTransition> {
        match self.state {
            HandoffState::PromotingUsb => {
                if trusted {
                    self.transition(HandoffState::UsbActive, true)
                } else {
                    self.transition(HandoffState::LanFallback, false)
                }
            }
            _ => None,
        }
    }

    /// A LAN session came up while no USB session is active. USB stays
    /// preferred: while `usb_active` this is a no-op standby leg.
    pub fn lan_established(&mut self) -> Option<HandoffTransition> {
        match self.state {
            HandoffState::Idle => self.transition(HandoffState::LanFallback, true),
            _ => None,
        }
    }

    /// The LAN leg dropped while it carried the mirror.
    pub fn lan_lost(&mut self) -> Option<HandoffTransition> {
        match self.state {
            HandoffState::LanFallback => self.transition(HandoffState::Idle, false),
            _ => None,
        }
    }

    /// Build the ack for the preserved session id.
    pub fn ack(&self, transport: HandoffTransport, accepted: bool) -> HandoffAck {
        HandoffAck {
            session_id: self.session_id,
            transport,
            accepted,
        }
    }

    /// Apply the device's handoff ack. Only an ack for the active session may
    /// switch transports; a stale/mismatched ack fails closed. An ack for a
    /// transport we are not promoting (or while not promoting) is ignored.
    pub fn apply_ack(
        &mut self,
        ack: &HandoffAck,
    ) -> Result<Option<HandoffTransition>, HandoffError> {
        ack.validate()
            .map_err(|e| HandoffError::InvalidAck(e.to_string()))?;
        if ack.session_id != self.session_id {
            return Err(HandoffError::SessionMismatch {
                expected: self.session_id,
                got: ack.session_id,
            });
        }
        if ack.transport != HandoffTransport::Usb || self.state != HandoffState::PromotingUsb {
            return Ok(None);
        }
        Ok(self.promoted(ack.accepted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: u64 = 0x0102_0304_0506_0708;

    fn machine() -> HandoffMachine {
        HandoffMachine::new(SESSION)
    }

    #[test]
    fn state_names_transports_match_the_ui_contract() {
        assert_eq!(HandoffState::Idle.as_str(), "idle");
        assert_eq!(HandoffState::UsbActive.as_str(), "usb_active");
        assert_eq!(HandoffState::LanFallback.as_str(), "lan_fallback");
        assert_eq!(HandoffState::PromotingUsb.as_str(), "promoting_usb");
        assert_eq!(HandoffState::Idle.transport(), None);
        assert_eq!(
            HandoffState::UsbActive.transport(),
            Some(HandoffTransport::Usb)
        );
        assert_eq!(
            HandoffState::LanFallback.transport(),
            Some(HandoffTransport::Lan)
        );
        assert_eq!(HandoffState::PromotingUsb.transport(), None);
    }

    #[test]
    fn usb_to_lan_and_back_preserves_the_session_id_and_rekeys_each_leg() {
        let mut m = machine();
        assert_eq!(m.state(), HandoffState::Idle);
        assert_eq!(m.key_epoch(), 0);

        let t = m.usb_connected().expect("idle -> usb_active");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::Idle, HandoffState::UsbActive)
        );
        assert_eq!(t.transport(), Some(HandoffTransport::Usb));
        assert!(t.rekey);
        assert_eq!(t.session_id, SESSION);
        assert_eq!((m.key_epoch(), t.key_epoch), (1, 1));

        let t = m.usb_lost(true).expect("usb_active -> lan_fallback");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::UsbActive, HandoffState::LanFallback)
        );
        assert_eq!(t.transport(), Some(HandoffTransport::Lan));
        assert!(t.rekey);
        assert_eq!(t.session_id, SESSION);
        assert_eq!((m.key_epoch(), t.key_epoch), (2, 2));

        let t = m.usb_connected().expect("lan_fallback -> promoting_usb");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::LanFallback, HandoffState::PromotingUsb)
        );
        assert_eq!(t.transport(), None);
        assert!(t.rekey, "USB probe opens a fresh leg");
        assert_eq!(t.session_id, SESSION);
        assert_eq!(m.key_epoch(), 3);

        let t = m.promoted(true).expect("promoting_usb -> usb_active");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::PromotingUsb, HandoffState::UsbActive)
        );
        assert_eq!(t.transport(), Some(HandoffTransport::Usb));
        assert!(t.rekey);
        assert_eq!(t.session_id, SESSION);
        assert_eq!(m.key_epoch(), 4);

        // No transition ever changes the session id.
        assert_eq!(m.session_id(), SESSION);
    }

    #[test]
    fn lan_only_session_enters_lan_fallback_when_idle() {
        let mut m = machine();
        let t = m.lan_established().expect("idle -> lan_fallback");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::Idle, HandoffState::LanFallback)
        );
        assert!(t.rekey);
        assert_eq!(t.session_id, SESSION);
        assert_eq!(m.key_epoch(), 1);

        let t = m.lan_lost().expect("lan_fallback -> idle");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::LanFallback, HandoffState::Idle)
        );
        assert!(!t.rekey);
        assert_eq!(m.key_epoch(), 1);
    }

    #[test]
    fn lan_standby_is_ignored_while_usb_is_active() {
        let mut m = machine();
        m.usb_connected().unwrap();
        assert_eq!(m.lan_established(), None);
        assert_eq!(m.state(), HandoffState::UsbActive);
        assert_eq!(m.key_epoch(), 1);
        assert_eq!(m.lan_lost(), None);
        assert_eq!(m.state(), HandoffState::UsbActive);
    }

    #[test]
    fn usb_lost_without_lan_goes_idle() {
        let mut m = machine();
        m.usb_connected().unwrap();
        let t = m.usb_lost(false).expect("usb_active -> idle");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::UsbActive, HandoffState::Idle)
        );
        assert!(!t.rekey, "no new leg without a reachable LAN peer");
        assert_eq!(m.key_epoch(), 1);
        assert_eq!(m.state(), HandoffState::Idle);
    }

    #[test]
    fn usb_lost_during_promotion_falls_back_to_live_lan() {
        let mut m = machine();
        m.usb_connected().unwrap();
        m.usb_lost(true).unwrap();
        m.usb_connected().unwrap(); // promoting_usb
        let t = m.usb_lost(true).expect("promoting_usb -> lan_fallback");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::PromotingUsb, HandoffState::LanFallback)
        );
        assert_eq!(t.transport(), Some(HandoffTransport::Lan));
        assert_eq!(t.session_id, SESSION);
    }

    #[test]
    fn failed_promotion_keeps_the_lan_leg_without_dropping_the_window() {
        let mut m = machine();
        m.lan_established().unwrap();
        let epoch_before = m.key_epoch();
        m.usb_connected().unwrap(); // promoting_usb
        let t = m.promoted(false).expect("promoting_usb -> lan_fallback");
        assert_eq!(
            (t.from, t.to),
            (HandoffState::PromotingUsb, HandoffState::LanFallback)
        );
        assert_eq!(t.transport(), Some(HandoffTransport::Lan));
        assert!(!t.rekey, "existing LAN leg stays live");
        assert_eq!(t.session_id, SESSION);
        assert_eq!(m.state(), HandoffState::LanFallback);
        assert!(m.key_epoch() > epoch_before);

        // A later USB reconnect can retry promotion.
        assert_eq!(m.usb_connected().unwrap().to, HandoffState::PromotingUsb);
        assert_eq!(m.promoted(true).unwrap().to, HandoffState::UsbActive);
    }

    #[test]
    fn invalid_transitions_are_ignored_without_side_effects() {
        let mut m = machine();
        assert_eq!(m.promoted(true), None);
        assert_eq!(m.usb_lost(true), None);
        assert_eq!(m.lan_lost(), None);
        assert_eq!(m.state(), HandoffState::Idle);
        assert_eq!(m.key_epoch(), 0);

        m.usb_connected().unwrap();
        let epoch = m.key_epoch();
        assert_eq!(m.usb_connected(), None, "duplicate attach");
        assert_eq!(m.promoted(true), None, "promotion without probe");
        assert_eq!(m.lan_lost(), None, "LAN loss while on USB");
        assert_eq!(m.state(), HandoffState::UsbActive);
        assert_eq!(m.key_epoch(), epoch);
    }

    #[test]
    fn ack_preserves_session_id_and_failed_ack_returns_to_lan() {
        let mut m = machine();
        m.lan_established().unwrap();
        m.usb_connected().unwrap(); // promoting_usb

        let ack = m.ack(HandoffTransport::Usb, true);
        assert_eq!(ack.session_id, SESSION);
        let bytes = ack.encode().unwrap();
        let decoded = HandoffAck::decode(&bytes).unwrap();
        let t = m
            .apply_ack(&decoded)
            .expect("valid ack")
            .expect("accepted promotion");
        assert_eq!(t.to, HandoffState::UsbActive);
        assert_eq!(t.session_id, SESSION);
    }

    #[test]
    fn rejected_ack_returns_to_lan_fallback() {
        let mut m = machine();
        m.lan_established().unwrap();
        m.usb_connected().unwrap();
        let ack = HandoffAck {
            session_id: SESSION,
            transport: HandoffTransport::Usb,
            accepted: false,
        };
        let t = m.apply_ack(&ack).unwrap().expect("rejection applied");
        assert_eq!(t.to, HandoffState::LanFallback);
        assert!(!t.rekey);
    }

    #[test]
    fn mismatched_session_ack_fails_closed() {
        let mut m = machine();
        m.lan_established().unwrap();
        m.usb_connected().unwrap();
        let ack = HandoffAck {
            session_id: SESSION + 1,
            transport: HandoffTransport::Usb,
            accepted: true,
        };
        assert_eq!(
            m.apply_ack(&ack),
            Err(HandoffError::SessionMismatch {
                expected: SESSION,
                got: SESSION + 1
            })
        );
        assert_eq!(m.state(), HandoffState::PromotingUsb);
    }

    #[test]
    fn ack_for_another_transport_or_outside_promotion_is_ignored() {
        let mut m = machine();
        m.lan_established().unwrap();
        m.usb_connected().unwrap();
        let lan_ack = HandoffAck {
            session_id: SESSION,
            transport: HandoffTransport::Lan,
            accepted: true,
        };
        assert_eq!(m.apply_ack(&lan_ack), Ok(None));
        assert_eq!(m.state(), HandoffState::PromotingUsb);

        let mut idle = machine();
        let usb_ack = HandoffAck {
            session_id: SESSION,
            transport: HandoffTransport::Usb,
            accepted: true,
        };
        assert_eq!(idle.apply_ack(&usb_ack), Ok(None));
        assert_eq!(idle.state(), HandoffState::Idle);
    }

    #[test]
    fn out_of_range_session_id_ack_is_invalid() {
        let mut m = machine();
        let bad = HandoffAck {
            session_id: u64::MAX,
            transport: HandoffTransport::Usb,
            accepted: true,
        };
        assert!(matches!(
            m.apply_ack(&bad),
            Err(HandoffError::InvalidAck(_))
        ));
    }
}
