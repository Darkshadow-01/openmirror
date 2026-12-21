use std::time::{SystemTime, UNIX_EPOCH};

use openmirror_core::protocol::continuity::HandoffTransport;
use openmirror_core::transport::handoff::HandoffTransition;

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

    /// Mark the LAN leg as established when no USB session owns the mirror.
    pub(crate) fn establish_lan(&self, serial_fallback: &str) -> Option<TransportHandoffPayload> {
        let transition = {
            let mut machine = self.handoff.lock().unwrap_or_else(|e| e.into_inner());
            machine.lan_established()
        }?;
        Some(self.handoff_payload(serial_fallback, &transition))
    }
}
