// Redacted connectivity diagnostics shared by the CLI (`diagnose --json`) and
// the desktop Settings panel. Probes never put keys, secrets or arbitrary
// environment text into the report: checks only carry fixed guidance, counts
// and status, and live session text is reduced to short slugs.

use std::collections::HashSet;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::discovery::{is_discovery_fingerprint, LanEndpoint, LAN_DEFAULT_PORT};
use crate::transport::adb::{AdbDevice, ADB_SERVER_PORT};

/// Default LAN forward port expected by desktop USB sessions.
pub const LOCAL_USB_PORT: u16 = 7100;
/// Bounded mDNS browse window used during diagnostics.
pub const MDNS_DIAGNOSTICS_TIMEOUT: Duration = Duration::from_millis(1200);
/// Per-port TCP reachability timeout.
pub const TCP_PROBE_TIMEOUT: Duration = Duration::from_millis(600);

pub const DIAGNOSTICS_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Ok,
    Warn,
    Error,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DiagnosticCheck {
    pub id: String,
    pub status: CheckStatus,
    pub summary: String,
    pub hint: Option<String>,
}

/// Live session facts supplied by the caller when available. Fields stay
/// `None`/false when the caller has no real data — diagnostics never guesses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SessionDiagnostics {
    pub connected: bool,
    pub transport: Option<String>,
    pub port: Option<u16>,
    /// Handoff route/state (`usb_active`, `lan_fallback`, …) when known.
    pub route: Option<String>,
    pub key_epoch: Option<u64>,
    pub sas_verified: Option<bool>,
    pub rtt_ms: Option<u32>,
    pub abr_bitrate_kbps: Option<u32>,
    /// Short error slug (e.g. `connect_failed`), never arbitrary text.
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DiagnosticsReport {
    pub version: u32,
    pub session: SessionDiagnostics,
    pub checks: Vec<DiagnosticCheck>,
}

/// Inputs known by the caller before probing. Values are used only to reach
/// probes; none of the host/fingerprint inputs are copied into the report.
#[derive(Clone, Debug, Default)]
pub struct DiagnosticsRequest {
    pub live: SessionDiagnostics,
    pub transport: Option<String>,
    pub lan_host: Option<String>,
    pub lan_port: Option<u16>,
    pub lan_fingerprint: Option<String>,
    pub local_port: Option<u16>,
    pub paired_fingerprints: Vec<String>,
}

#[async_trait]
pub trait DiagnosticsProbe: Send + Sync {
    async fn adb_devices(&self) -> Result<Vec<AdbDevice>, String>;
    async fn keychain_accessible(&self) -> Result<bool, String>;
    async fn mdns_endpoints(&self, timeout: Duration) -> Result<Vec<LanEndpoint>, String>;
    async fn tcp_reachable(&self, host: &str, port: u16) -> bool;
    /// Whether a trust pin exists for this discovery fingerprint.
    fn trust_pinned(&self, fingerprint_hex: &str) -> Result<bool, String>;
}

/// Real OS / network probes.
pub struct SystemProbe;

async fn tcp_reachable(host: &str, port: u16, timeout: Duration) -> bool {
    if host.trim().is_empty() || port == 0 {
        return false;
    }
    matches!(
        tokio::time::timeout(timeout, tokio::net::TcpStream::connect((host, port))).await,
        Ok(Ok(_))
    )
}

#[async_trait]
impl DiagnosticsProbe for SystemProbe {
    async fn adb_devices(&self) -> Result<Vec<AdbDevice>, String> {
        crate::transport::adb::list_devices()
            .await
            .map_err(|_| "adb_unavailable".to_string())
    }

    async fn keychain_accessible(&self) -> Result<bool, String> {
        crate::crypto::keystore::probe_keychain()
            .map(|_| true)
            .map_err(|_| "keychain_unavailable".to_string())
    }

    async fn mdns_endpoints(&self, timeout: Duration) -> Result<Vec<LanEndpoint>, String> {
        tokio::task::spawn_blocking(move || {
            crate::discovery::browser::discover_lan_devices(timeout)
        })
        .await
        .map_err(|_| "mdns_failed".to_string())?
        .map_err(|_| "mdns_failed".to_string())
    }

    async fn tcp_reachable(&self, host: &str, port: u16) -> bool {
        tcp_reachable(host, port, TCP_PROBE_TIMEOUT).await
    }

    fn trust_pinned(&self, fingerprint_hex: &str) -> Result<bool, String> {
        use crate::discovery::pairing::{KeychainPeerPins, PeerPinStore};
        KeychainPeerPins::new()
            .pinned_key(fingerprint_hex)
            .map(|key| key.is_some())
            .map_err(|_| "keychain_unavailable".to_string())
    }
}

fn check(
    id: &str,
    status: CheckStatus,
    summary: impl Into<String>,
    hint: Option<&str>,
) -> DiagnosticCheck {
    DiagnosticCheck {
        id: id.to_string(),
        status,
        summary: summary.into(),
        hint: hint.map(str::to_string),
    }
}

fn ok(id: &str, summary: impl Into<String>) -> DiagnosticCheck {
    check(id, CheckStatus::Ok, summary, None)
}

fn slug(value: &str, max_len: usize) -> Option<String> {
    let trimmed = value.trim();
    if !trimmed.is_empty()
        && trimmed.len() <= max_len
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn sanitize_session(mut live: SessionDiagnostics) -> SessionDiagnostics {
    live.transport = live.transport.and_then(|value| slug(&value, 16));
    live.route = live.route.and_then(|value| slug(&value, 32));
    live.last_error = live.last_error.and_then(|value| slug(&value, 48));
    live
}

/// Run every diagnostic probe and return one redacted report.
pub async fn diagnose(
    probe: &dyn DiagnosticsProbe,
    request: &DiagnosticsRequest,
) -> DiagnosticsReport {
    let (adb_result, keychain_result, mdns_result) = tokio::join!(
        probe.adb_devices(),
        probe.keychain_accessible(),
        probe.mdns_endpoints(MDNS_DIAGNOSTICS_TIMEOUT),
    );

    let discovered: Vec<LanEndpoint> = mdns_result.clone().unwrap_or_default();

    let adb_check = match &adb_result {
        Ok(devices) => {
            if devices.is_empty() {
                check(
                    "adb",
                    CheckStatus::Warn,
                    "ADB server is reachable but no devices are attached",
                    Some(
                        "Connect the phone over USB, enable USB debugging, and accept the RSA prompt; for wireless use Android 11+ Wireless debugging.",
                    ),
                )
            } else {
                let ready = devices.iter().filter(|d| d.state == "device").count();
                let other = devices.len() - ready;
                if other > 0 {
                    check(
                        "adb",
                        CheckStatus::Warn,
                        format!(
                            "{} ADB device(s): {ready} ready, {other} unauthorized or offline",
                            devices.len()
                        ),
                        Some(
                            "Unlock the phone, accept the USB debugging prompt, and reconnect the cable; then re-run diagnostics.",
                        ),
                    )
                } else {
                    ok(
                        "adb",
                        format!("{ready} ADB device(s) ready"),
                    )
                }
            }
        }
        Err(_) => check(
            "adb",
            CheckStatus::Error,
            format!(
                "ADB is unavailable: cannot reach the ADB server on 127.0.0.1:{ADB_SERVER_PORT}"
            ),
            Some(
                "Install Android Platform Tools (adb), put `adb` on PATH, and run `adb start-server`; on Linux also check udev permissions.",
            ),
        ),
    };

    let keychain_check = match keychain_result {
        Ok(true) => ok("keychain", "System keychain access is available"),
        _ => check(
            "keychain",
            CheckStatus::Error,
            "System keychain is not accessible",
            Some(
                "Unlock the system keychain/Secret Service (for example gnome-keyring or KWallet), then retry. The desktop identity and LAN trust pins cannot be saved without it.",
            ),
        ),
    };

    let mdns_check = match &mdns_result {
        Ok(endpoints) if endpoints.is_empty() => check(
            "mdns",
            CheckStatus::Warn,
            "mDNS discovery found no OpenMirror devices",
            Some(
                "Keep the phone and desktop on the same non-isolated network, make sure the Android OpenMirror service is running and advertising, and allow mDNS UDP 5353.",
            ),
        ),
        Ok(endpoints) => ok(
            "mdns",
            format!("mDNS discovery found {} OpenMirror device(s)", endpoints.len()),
        ),
        Err(_) => check(
            "mdns",
            CheckStatus::Error,
            "mDNS discovery failed",
            Some(
                "Check that the local mDNS resolver is running and that UDP 5353 is not blocked by a firewall or network isolation.",
            ),
        ),
    };

    // LAN reachability target: explicit session target first, otherwise the
    // first validated mDNS discovery result.
    let reach_target: Option<(String, u16)> = match request
        .lan_host
        .as_deref()
        .map(str::trim)
        .filter(|host| !host.is_empty())
    {
        Some(host) => Some((
            host.to_string(),
            request.lan_port.unwrap_or(LAN_DEFAULT_PORT),
        )),
        None => discovered.first().map(|e| (e.host.clone(), e.port)),
    };

    let lan_check = match &reach_target {
        Some((host, port)) => {
            if probe.tcp_reachable(host, *port).await {
                ok("lan_reachability", format!("LAN endpoint is reachable on TCP {port}"))
            } else {
                check(
                    "lan_reachability",
                    CheckStatus::Error,
                    format!("LAN endpoint is not reachable on TCP {port}"),
                    Some(
                        "Confirm the phone is on the same network, the OpenMirror Android service is running, and inbound TCP 7200 is allowed. VPNs and AP/guest-network isolation block LAN traffic.",
                    ),
                )
            }
        }
        None => check(
            "lan_reachability",
            CheckStatus::Unavailable,
            "No LAN endpoint to check",
            Some(
                "Connect over Wi-Fi or wait for mDNS discovery to find a device, then re-run diagnostics.",
            ),
        ),
    };

    let transport = request
        .transport
        .as_deref()
        .or(request.live.transport.as_deref())
        .map(|t| t.to_ascii_lowercase());
    let is_lan = matches!(transport.as_deref(), Some("wifi" | "lan" | "wlan"));
    let listening_check = if is_lan && request.local_port.is_none() {
        check(
            "listening_port",
            CheckStatus::Unavailable,
            "No local listening port is expected for a LAN client session",
            Some(
                "The phone listens on TCP 7200; verify it is reachable from this desktop and allowed by host and phone firewalls.",
            ),
        )
    } else {
        let port = request.local_port.unwrap_or(LOCAL_USB_PORT);
        if probe.tcp_reachable("127.0.0.1", port).await {
            ok("listening_port", format!("Local port {port} is listening"))
        } else if request.live.connected {
            check(
                "listening_port",
                CheckStatus::Error,
                format!("Local session port {port} is not listening"),
                Some(
                    "Reconnect to recreate the ADB forward, or run `adb forward tcp:7100 tcp:7100`; check `adb forward --list` and ensure no other process holds the port.",
                ),
            )
        } else {
            check(
                "listening_port",
                CheckStatus::Warn,
                format!("Local port {port} is not listening"),
                Some(
                    "Start a mirror session, or forward the port with `adb forward tcp:7100 tcp:7100`; if another process holds the port, connect with a different --port.",
                ),
            )
        }
    };

    let mdns_empty = matches!(&mdns_result, Ok(endpoints) if endpoints.is_empty());
    let adb_failed = adb_check.status == CheckStatus::Error;
    let lan_unreachable = lan_check.status == CheckStatus::Error;
    let firewall_check = if mdns_empty || mdns_result.is_err() || lan_unreachable {
        check(
            "firewall",
            CheckStatus::Warn,
            "Likely firewall or network isolation affecting discovery/LAN",
            Some(
                "Allow UDP 5353 (mDNS) and TCP 7200 (LAN mirroring) through host firewalls; keep local TCP 5037 (ADB server) reachable and avoid VPNs or guest/isolated Wi-Fi.",
            ),
        )
    } else if adb_failed {
        check(
            "firewall",
            CheckStatus::Warn,
            "ADB server may be stopped or local TCP 5037 is blocked",
            Some(
                "Run `adb start-server` and allow local TCP 5037. Also allow UDP 5353 and TCP 7200 if you use Wi-Fi LAN mirroring.",
            ),
        )
    } else {
        ok("firewall", "No likely firewall indicators detected")
    };

    // Trust-pin checks: explicit paired registry fingerprints, the active LAN
    // peer, and the discovered endpoint matching the reachability target.
    let mut fingerprint_set = HashSet::new();
    let mut fingerprints = Vec::new();
    let mut push_fp = |candidate: Option<&str>| {
        if let Some(fp) = candidate.filter(|fp| is_discovery_fingerprint(fp)) {
            if fingerprint_set.insert(fp.to_string()) {
                fingerprints.push(fp.to_string());
            }
        }
    };
    for fp in &request.paired_fingerprints {
        push_fp(Some(fp));
    }
    push_fp(request.lan_fingerprint.as_deref());
    if let Some((_, port)) = &reach_target {
        if let Some(endpoint) = discovered.iter().find(|e| {
            request
                .lan_host
                .as_deref()
                .map(|host| e.host == host.trim())
                .unwrap_or(true)
                && (e.port == *port || request.lan_port.is_none())
        }) {
            push_fp(Some(&endpoint.fingerprint_hex));
        }
    }

    let trust_pin_check = if fingerprints.is_empty() {
        check(
            "trust_pin",
            CheckStatus::Unavailable,
            "No LAN peer trust pin to check",
            Some("Pair over Wi-Fi or let mDNS discovery find a device, then re-run diagnostics."),
        )
    } else {
        let mut missing = 0usize;
        let mut failed = false;
        for fp in &fingerprints {
            match probe.trust_pinned(fp) {
                Ok(true) => {}
                Ok(false) => missing += 1,
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        let total = fingerprints.len();
        if failed {
            check(
                "trust_pin",
                CheckStatus::Error,
                "Could not read trust pins from the system keychain",
                Some(
                    "Unlock the system keychain/Secret Service and retry; trust pins live in the keychain.",
                ),
            )
        } else if missing > 0 {
            let summary = if total == 1 {
                "No trust pin is stored for the discovered LAN peer".to_string()
            } else {
                format!("{missing} of {total} LAN peer(s) have no trust pin stored")
            };
            check(
                "trust_pin",
                CheckStatus::Warn,
                summary,
                Some(
                    "Compare the six-word SAS on both screens and confirm it to pin the peer key; a first LAN pairing requires SAS confirmation.",
                ),
            )
        } else if total == 1 {
            ok("trust_pin", "LAN peer trust pin is present")
        } else {
            ok(
                "trust_pin",
                format!("All {total} LAN peer trust pins are present"),
            )
        }
    };

    DiagnosticsReport {
        version: DIAGNOSTICS_VERSION,
        session: sanitize_session(request.live.clone()),
        checks: vec![
            adb_check,
            keychain_check,
            mdns_check,
            lan_check,
            listening_check,
            firewall_check,
            trust_pin_check,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::Platform;

    struct FakeProbe {
        adb: Result<Vec<AdbDevice>, String>,
        keychain: Result<bool, String>,
        mdns: Result<Vec<LanEndpoint>, String>,
        reachable: bool,
        pinned: Result<bool, String>,
    }

    impl Default for FakeProbe {
        fn default() -> Self {
            Self {
                adb: Ok(vec![AdbDevice {
                    serial: "SER123".into(),
                    state: "device".into(),
                }]),
                keychain: Ok(true),
                mdns: Ok(vec![]),
                reachable: false,
                pinned: Ok(true),
            }
        }
    }

    #[async_trait]
    impl DiagnosticsProbe for FakeProbe {
        async fn adb_devices(&self) -> Result<Vec<AdbDevice>, String> {
            self.adb.clone()
        }
        async fn keychain_accessible(&self) -> Result<bool, String> {
            self.keychain.clone()
        }
        async fn mdns_endpoints(&self, _timeout: Duration) -> Result<Vec<LanEndpoint>, String> {
            self.mdns.clone()
        }
        async fn tcp_reachable(&self, _host: &str, _port: u16) -> bool {
            self.reachable
        }
        fn trust_pinned(&self, _fingerprint_hex: &str) -> Result<bool, String> {
            self.pinned.clone()
        }
    }

    fn endpoint() -> LanEndpoint {
        LanEndpoint {
            fingerprint_hex: "0011223344556677".into(),
            label: "Pixel 8".into(),
            platform: Platform::Android,
            capabilities: 1,
            host: "192.168.1.20".into(),
            port: LAN_DEFAULT_PORT,
        }
    }

    fn get<'a>(report: &'a DiagnosticsReport, id: &str) -> &'a DiagnosticCheck {
        report
            .checks
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("missing check {id}"))
    }

    #[tokio::test]
    async fn no_adb_is_detected_with_actionable_hint() {
        let probe = FakeProbe {
            adb: Err("adb missing at /home/alice/secret TOKEN=abc".into()),
            ..FakeProbe::default()
        };
        let report = diagnose(&probe, &DiagnosticsRequest::default()).await;
        let adb = get(&report, "adb");
        assert_eq!(adb.status, CheckStatus::Error);
        assert!(adb.summary.contains("ADB is unavailable"));
        assert!(adb.hint.as_deref().unwrap().contains("start-server"));
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("SECRET"));
        assert!(!json.contains("/home/alice"));
    }

    #[tokio::test]
    async fn missing_keychain_and_untrusted_pin_are_detected() {
        let probe = FakeProbe {
            keychain: Err("keychain SECRET_TOKEN /home/alice".into()),
            mdns: Ok(vec![endpoint()]),
            pinned: Ok(false),
            ..FakeProbe::default()
        };
        let report = diagnose(&probe, &DiagnosticsRequest::default()).await;
        let keychain = get(&report, "keychain");
        assert_eq!(keychain.status, CheckStatus::Error);
        assert!(keychain.hint.as_deref().unwrap().contains("keychain"));
        let pin = get(&report, "trust_pin");
        assert_eq!(pin.status, CheckStatus::Warn);
        assert!(pin.hint.as_deref().unwrap().contains("SAS"));
    }

    #[tokio::test]
    async fn mdns_filtered_reports_warn_firewall_hint_and_unavailable_lan() {
        let probe = FakeProbe {
            mdns: Ok(vec![]),
            ..FakeProbe::default()
        };
        let report = diagnose(&probe, &DiagnosticsRequest::default()).await;
        assert_eq!(get(&report, "mdns").status, CheckStatus::Warn);
        assert_eq!(
            get(&report, "lan_reachability").status,
            CheckStatus::Unavailable
        );
        let firewall = get(&report, "firewall");
        assert_eq!(firewall.status, CheckStatus::Warn);
        let hint = firewall.hint.as_deref().unwrap();
        assert!(hint.contains("5353"));
        assert!(hint.contains("7200"));
    }

    #[tokio::test]
    async fn unreachable_and_unlistening_ports_are_detected() {
        let probe = FakeProbe {
            reachable: false,
            ..FakeProbe::default()
        };
        let request = DiagnosticsRequest {
            transport: Some("usb".into()),
            lan_host: Some("192.168.1.20".into()),
            lan_port: Some(LAN_DEFAULT_PORT),
            local_port: Some(LOCAL_USB_PORT),
            live: SessionDiagnostics {
                connected: true,
                ..SessionDiagnostics::default()
            },
            ..DiagnosticsRequest::default()
        };
        let report = diagnose(&probe, &request).await;
        let lan = get(&report, "lan_reachability");
        assert_eq!(lan.status, CheckStatus::Error);
        assert!(lan.hint.as_deref().unwrap().contains("7200"));
        let listening = get(&report, "listening_port");
        assert_eq!(listening.status, CheckStatus::Error);
        assert!(listening.summary.contains("7100"));
    }

    #[tokio::test]
    async fn pinned_peer_and_reachable_ports_are_ok() {
        let probe = FakeProbe {
            mdns: Ok(vec![endpoint()]),
            reachable: true,
            pinned: Ok(true),
            ..FakeProbe::default()
        };
        let request = DiagnosticsRequest {
            transport: Some("usb".into()),
            local_port: Some(LOCAL_USB_PORT),
            ..DiagnosticsRequest::default()
        };
        let report = diagnose(&probe, &request).await;
        assert_eq!(get(&report, "lan_reachability").status, CheckStatus::Ok);
        assert_eq!(get(&report, "listening_port").status, CheckStatus::Ok);
        assert_eq!(get(&report, "trust_pin").status, CheckStatus::Ok);
        assert_eq!(get(&report, "firewall").status, CheckStatus::Ok);
    }

    #[tokio::test]
    async fn report_is_redacted_and_omits_identifiers_and_secrets() {
        let probe = FakeProbe {
            adb: Err("SECRET_ADB_TOKEN /home/alice/.android/adbkey".into()),
            keychain: Err("SECRET_KEYCHAIN_TOKEN /home/alice/.local/share".into()),
            mdns: Err("SECRET_MDNS_TOKEN /home/alice".into()),
            pinned: Err("SECRET_PIN_TOKEN".into()),
            ..FakeProbe::default()
        };
        let request = DiagnosticsRequest {
            transport: Some("usb".into()),
            lan_host: Some("192.168.1.20".into()),
            lan_port: Some(LAN_DEFAULT_PORT),
            lan_fingerprint: Some("0011223344556677".into()),
            paired_fingerprints: vec!["8899aabbccddeeff".into()],
            live: SessionDiagnostics {
                connected: true,
                transport: Some("usb".into()),
                route: Some("SECRET ROUTE".into()),
                sas_verified: Some(false),
                last_error: Some("clipboard SECRET_TOKEN /home/alice".into()),
                ..SessionDiagnostics::default()
            },
            ..DiagnosticsRequest::default()
        };
        let report = diagnose(&probe, &request).await;
        let json = serde_json::to_string(&report).unwrap();
        for forbidden in [
            "SECRET",
            "/home/alice",
            "192.168.1.20",
            "0011223344556677",
            "8899aabbccddeeff",
            "SER123",
        ] {
            assert!(
                !json.contains(forbidden),
                "report leaked {forbidden}: {json}"
            );
        }
        // Invalid free-text live fields are dropped, not echoed.
        assert_eq!(report.session.route, None);
        assert_eq!(report.session.last_error, None);
        assert_eq!(report.session.transport.as_deref(), Some("usb"));
        // Session-only checks stay honest when no live data exists.
        let empty = diagnose(&FakeProbe::default(), &DiagnosticsRequest::default()).await;
        assert!(!empty.session.connected);
        assert_eq!(empty.session.rtt_ms, None);
        assert_eq!(empty.session.key_epoch, None);
    }

    #[tokio::test]
    async fn system_probe_detects_local_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let _ = listener.accept();
        });
        assert!(SystemProbe.tcp_reachable("127.0.0.1", port).await);
        let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let closed_port = closed.local_addr().unwrap().port();
        drop(closed);
        assert!(!SystemProbe.tcp_reachable("127.0.0.1", closed_port).await);
    }
}
