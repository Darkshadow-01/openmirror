// Connection diagnostics command: thin desktop adapter over the shared core
// diagnostics so the CLI (`diagnose --json`) and Settings panel report the
// same redacted checks.

use std::sync::Arc;

use openmirror_core::diagnostics::{
    diagnose, DiagnosticsReport, DiagnosticsRequest, SessionDiagnostics, SystemProbe,
};
use tauri::State;

use super::{ContinuityState, DatabaseState, SessionState, ACTIVE_SERIALS};

struct Target {
    transport: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    fingerprint: Option<String>,
}

fn build_request(
    target: Target,
    connected: bool,
    sas_verified: Option<bool>,
    continuity: &ContinuityState,
    paired_fingerprints: Vec<String>,
) -> DiagnosticsRequest {
    let Target {
        transport,
        host,
        port,
        fingerprint,
    } = target;
    let (route, key_epoch) = continuity.handoff_snapshot();
    let is_lan = matches!(transport.as_deref(), Some("wifi" | "lan" | "wlan"));
    let live = SessionDiagnostics {
        connected,
        transport: transport.clone(),
        port,
        route: connected.then_some(route),
        key_epoch: connected.then_some(key_epoch),
        sas_verified: if connected { sas_verified } else { None },
        rtt_ms: continuity.last_rtt_ms(),
        abr_bitrate_kbps: continuity.abr_bitrate_kbps(),
        last_error: None,
    };
    let has_host = host.is_some();
    DiagnosticsRequest {
        live,
        transport,
        lan_host: host,
        lan_port: if has_host || is_lan { port } else { None },
        lan_fingerprint: fingerprint,
        local_port: if is_lan { None } else { port },
        paired_fingerprints,
    }
}

/// Run redacted connectivity diagnostics for the desktop Settings panel.
/// Optional target fields come from the active session; omitted fields are
/// reported honestly as unavailable rather than guessed.
#[tauri::command]
#[specta::specta]
pub async fn diagnose_connection(
    transport: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    fingerprint: Option<String>,
    continuity: State<'_, Arc<ContinuityState>>,
    session_state: State<'_, SessionState>,
    db_state: State<'_, Arc<DatabaseState>>,
) -> Result<DiagnosticsReport, String> {
    let active_usb = !ACTIVE_SERIALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty();
    let lan_active = continuity.lan_active().await;
    let connected = active_usb || lan_active;
    let effective_transport = transport.or_else(|| {
        if active_usb {
            Some("usb".to_string())
        } else if lan_active {
            Some("lan".to_string())
        } else {
            None
        }
    });
    let sas_verified = if connected {
        if active_usb {
            Some(*session_state.sas_verified.lock().await)
        } else {
            Some(continuity.is_unlocked())
        }
    } else {
        None
    };
    let paired_fingerprints = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .and_then(|db| db.list_paired_devices().ok())
            .map(|devices| {
                devices
                    .into_iter()
                    .map(|device| device.fingerprint_hex)
                    .collect()
            })
            .unwrap_or_default()
    };
    let request = build_request(
        Target {
            transport: effective_transport,
            host,
            port,
            fingerprint,
        },
        connected,
        sas_verified,
        continuity.inner(),
        paired_fingerprints,
    );
    Ok(diagnose(&SystemProbe, &request).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_request_maps_live_session_and_keeps_identifiers_out_of_inputs() {
        let continuity = ContinuityState::new();
        continuity.usb_connected("SER123");
        continuity.set_last_rtt_us(45_200);
        continuity.set_abr_bitrate_kbps(12_000);
        let request = build_request(
            Target {
                transport: Some("usb".into()),
                host: Some("192.168.1.20".into()),
                port: Some(7100),
                fingerprint: Some("0011223344556677".into()),
            },
            true,
            Some(false),
            &continuity,
            vec!["8899aabbccddeeff".into()],
        );
        assert_eq!(request.live.route.as_deref(), Some("usb_active"));
        assert_eq!(request.live.key_epoch, Some(1));
        assert_eq!(request.live.transport.as_deref(), Some("usb"));
        assert_eq!(request.live.port, Some(7100));
        assert_eq!(request.live.sas_verified, Some(false));
        assert_eq!(request.live.rtt_ms, Some(46));
        assert_eq!(request.live.abr_bitrate_kbps, Some(12_000));
        assert_eq!(request.local_port, Some(7100));
        assert_eq!(request.lan_host, Some("192.168.1.20".into()));
        assert_eq!(request.paired_fingerprints, vec!["8899aabbccddeeff"]);
    }

    #[test]
    fn lan_request_uses_lan_target_and_no_local_port() {
        let continuity = ContinuityState::new();
        let request = build_request(
            Target {
                transport: Some("lan".into()),
                host: Some("192.168.1.20".into()),
                port: Some(7200),
                fingerprint: Some("0011223344556677".into()),
            },
            false,
            None,
            &continuity,
            vec![],
        );
        assert!(!request.live.connected);
        assert_eq!(request.live.route, None);
        assert_eq!(request.live.key_epoch, None);
        assert_eq!(request.live.sas_verified, None);
        assert_eq!(request.live.rtt_ms, None);
        assert_eq!(request.local_port, None);
        assert_eq!(request.lan_host, Some("192.168.1.20".into()));
        assert_eq!(request.lan_port, Some(7200));
        assert_eq!(
            request.lan_fingerprint.as_deref(),
            Some("0011223344556677")
        );
    }
}
