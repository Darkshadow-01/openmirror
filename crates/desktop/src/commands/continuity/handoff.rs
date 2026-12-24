use std::time::{SystemTime, UNIX_EPOCH};

use openmirror_core::protocol::continuity::HandoffTransport;
use openmirror_core::transport::handoff::{HandoffState, HandoffTransition};

use super::{ContinuityState, TransportHandoffPayload};

pub(super) fn fresh_session_id() -> u64 {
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
    fn handoff_payload_for(&self, serial: &str, t: &HandoffTransition) -> TransportHandoffPayload {
        let carrier = t
            .transport()
            .or_else(|| t.from.transport())
            .expect("a transition always involves a transport");
        let transport = transport_name(carrier);
        // Truthful session-audit trail for every USB/LAN leg transition.
        tracing::info!(
            session_id = t.session_id,
            key_epoch = t.key_epoch,
            rekey = t.rekey,
            serial,
            transport,
            handoff = t.to.as_str(),
            "session handoff audit"
        );
        TransportHandoffPayload {
            serial: serial.to_string(),
            transport: transport.to_string(),
            handoff: t.to.as_str().to_string(),
            rtt_ms: None,
        }
    }

    pub(super) fn handoff_payload(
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
        self.handoff_payload_for(&serial, t)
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
        if machine.state() == HandoffState::PromotingUsb {
            // USB session came up right now; its keys are fresh, so the probe
            // is already confirmed.
            if let Some(t) = machine.promoted(true) {
                out.push(self.handoff_payload(serial, &t));
            }
        }
        out
    }

    /// USB attach attempt while a LAN fallback is live: enters `promoting_usb`
    /// on a fresh probe leg so the UI can show the attempt honestly. A fresh
    /// USB session from `idle` still waits for `usb_connected` after the first
    /// frame.
    pub fn usb_promoting(&self, serial: &str) -> Vec<TransportHandoffPayload> {
        let mut machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
        if machine.state() != HandoffState::LanFallback {
            return Vec::new();
        }
        match machine.usb_connected() {
            Some(t) => vec![self.handoff_payload(serial, &t)],
            None => Vec::new(),
        }
    }

    /// USB promotion attempt failed before becoming the active mirror leg.
    /// Returns to the still-live LAN leg without dropping the session.
    pub fn usb_promotion_failed(&self, serial: &str) -> Vec<TransportHandoffPayload> {
        let mut machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
        if machine.state() != HandoffState::PromotingUsb {
            return Vec::new();
        }
        match machine.promoted(false) {
            Some(t) => vec![self.handoff_payload(serial, &t)],
            None => Vec::new(),
        }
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
            out.push(self.handoff_payload_for(serial, &t));
        }
        out
    }

    /// The live LAN leg dropped; returns `idle` when it carried the mirror.
    pub fn lan_lost(&self, serial: &str) -> Vec<TransportHandoffPayload> {
        let mut machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
        match machine.lan_lost() {
            Some(t) => vec![self.handoff_payload_for(serial, &t)],
            None => Vec::new(),
        }
    }

    /// Mark the LAN leg as established when no USB session owns the mirror.
    pub(crate) fn establish_lan(&self, serial_fallback: &str) -> Option<TransportHandoffPayload> {
        let transition = {
            let mut machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
            machine.lan_established()
        }?;
        Some(self.handoff_payload(serial_fallback, &transition))
    }
}
