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
    last_error: Option<String>,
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
        last_error,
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

/// Fill missing target fields from the live desktop state. Explicit values
/// (tests or a caller that already knows the target) win; otherwise a USB or
/// LAN session contributes its real port/host/fingerprint.
fn resolve_target(
    provided: Target,
    active_usb: bool,
    lan_active: bool,
    usb_port: Option<u16>,
    lan_target: Option<(String, u16, String)>,
) -> Target {
    let Target {
        transport,
        host,
        port,
        fingerprint,
    } = provided;
    let lan_target = if lan_active { lan_target } else { None };
    let transport = transport.or_else(|| {
        if active_usb {
            Some("usb".to_string())
        } else if lan_active {
            Some("lan".to_string())
        } else {
            None
        }
    });
    let is_lan = matches!(transport.as_deref(), Some("wifi" | "lan" | "wlan"));
    let host = host.or_else(|| {
        if is_lan {
            lan_target.as_ref().map(|(host, _, _)| host.clone())
        } else {
            None
        }
    });
    let port = port.or_else(|| {
        if active_usb && !is_lan {
            usb_port
        } else if is_lan {
            lan_target.as_ref().map(|(_, port, _)| *port)
        } else {
            None
        }
    });
    let fingerprint = fingerprint.or_else(|| {
        if is_lan {
            lan_target.as_ref().map(|(_, _, fp)| fp.clone())
        } else {
            None
        }
    });
    Target {
        transport,
        host,
        port,
        fingerprint,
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
    let target = resolve_target(
        Target {
            transport,
            host,
            port,
            fingerprint,
        },
        active_usb,
        lan_active,
        session_state.active_port().await,
        continuity.lan_target(),
    );
    let sas_verified = if connected {
        if active_usb {
            Some(*session_state.sas_verified.lock().await)
        } else {
            Some(continuity.is_unlocked())
        }
    } else {
        None
    };
    let last_error = continuity
        .last_error()
        .or(session_state.last_error().await);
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
        target,
        connected,
        sas_verified,
        continuity.inner(),
        paired_fingerprints,
        last_error,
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
            Some("protocol_error".into()),
        );
        assert_eq!(request.live.route.as_deref(), Some("usb_active"));
        assert_eq!(request.live.key_epoch, Some(1));
        assert_eq!(request.live.transport.as_deref(), Some("usb"));
        assert_eq!(request.live.port, Some(7100));
        assert_eq!(request.live.sas_verified, Some(false));
        assert_eq!(request.live.rtt_ms, Some(46));
        assert_eq!(request.live.abr_bitrate_kbps, Some(12_000));
        assert_eq!(request.live.last_error.as_deref(), Some("protocol_error"));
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
            None,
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

    #[test]
    fn resolve_target_uses_live_usb_port_and_stored_lan_target() {
        let usb = resolve_target(
            Target {
                transport: None,
                host: None,
                port: None,
                fingerprint: None,
            },
            true,
            false,
            Some(7105),
            None,
        );
        assert_eq!(usb.transport.as_deref(), Some("usb"));
        assert_eq!(usb.port, Some(7105));
        assert_eq!(usb.host, None);

        let lan = resolve_target(
            Target {
                transport: None,
                host: None,
                port: None,
                fingerprint: None,
            },
            false,
            true,
            None,
            Some((
                "192.168.1.20".into(),
                7200,
                "0011223344556677".into(),
            )),
        );
        assert_eq!(lan.transport.as_deref(), Some("lan"));
        assert_eq!(lan.host.as_deref(), Some("192.168.1.20"));
        assert_eq!(lan.port, Some(7200));
        assert_eq!(lan.fingerprint.as_deref(), Some("0011223344556677"));

        // Explicit args win over stored state.
        let explicit = resolve_target(
            Target {
                transport: Some("lan".into()),
                host: Some("10.0.0.5".into()),
                port: Some(7300),
                fingerprint: None,
            },
            false,
            false,
            None,
            Some(("192.168.1.20".into(), 7200, "0011223344556677".into())),
        );
        assert_eq!(explicit.host.as_deref(), Some("10.0.0.5"));
        assert_eq!(explicit.port, Some(7300));
        assert_eq!(explicit.fingerprint, None);
    }

    #[tokio::test]
    async fn session_error_slugs_are_tracked_and_cleared() {
        let state = SessionState::new();
        state.set_last_error("timeout").await;
        assert_eq!(state.last_error().await.as_deref(), Some("timeout"));
        state.clear_last_error().await;
        assert_eq!(state.last_error().await, None);

        let continuity = ContinuityState::new();
        continuity.record_error("lan_connect_failed");
        assert_eq!(continuity.last_error().as_deref(), Some("lan_connect_failed"));
        continuity.clear_last_error();
        assert_eq!(continuity.last_error(), None);
    }
}
