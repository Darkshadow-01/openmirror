// mDNS browse adapter (PHASE_2 §1) on mdns-sd. The socket layer is thin on
// purpose: every value mdns-sd hands us goes through the bounded TXT contract
// in the parent module before it becomes a `LanEndpoint`.

use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::discovery::{LanAdvertisement, LanEndpoint, LAN_SERVICE_TYPE};
use crate::error::DiscoveryError;

/// Cap on devices returned from one browse; discovery is untrusted input.
pub const MAX_DISCOVERED_ENDPOINTS: usize = 32;

/// Browse `_openmirror._tcp.local.` for `timeout` and return validated
/// endpoints (one per fingerprint, newest record wins). The daemon is shut
/// down before returning, so a caller may invoke this per UI refresh.
pub fn discover_lan_devices(timeout: Duration) -> Result<Vec<LanEndpoint>, DiscoveryError> {
    let daemon = ServiceDaemon::new()
        .map_err(|e| DiscoveryError::InvalidRecord(format!("mdns daemon unavailable: {e}")))?;
    let receiver = daemon
        .browse(LAN_SERVICE_TYPE)
        .map_err(|e| DiscoveryError::InvalidRecord(format!("mdns browse failed: {e}")))?;

    let deadline = Instant::now() + timeout;
    let mut endpoints: Vec<LanEndpoint> = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match receiver.recv_timeout(remaining) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let Some(endpoint) = endpoint_from_info(&info) else {
                    continue;
                };
                if let Some(slot) = endpoints
                    .iter_mut()
                    .find(|known| known.fingerprint_hex == endpoint.fingerprint_hex)
                {
                    *slot = endpoint;
                } else if endpoints.len() < MAX_DISCOVERED_ENDPOINTS {
                    endpoints.push(endpoint);
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }

    let _ = daemon.stop_browse(LAN_SERVICE_TYPE);
    let _ = daemon.shutdown();
    Ok(endpoints)
}

fn endpoint_from_info(info: &ServiceInfo) -> Option<LanEndpoint> {
    let txt: Vec<(&str, &str)> = info
        .get_properties()
        .iter()
        .map(|property| (property.key(), property.val_str()))
        .collect();
    let host = info
        .get_addresses()
        .iter()
        .find(|addr| addr.is_ipv4())
        .or_else(|| info.get_addresses().iter().next())?
        .to_string();
    endpoint_from_service(
        info.get_type(),
        info.get_fullname(),
        &host,
        info.get_port(),
        &txt,
    )
    .ok()
}

/// Pure mapping seam: mocked or real service records → validated endpoint.
/// Foreign service types, invalid TXT, and invalid endpoints are rejected.
pub fn endpoint_from_service(
    service_type: &str,
    fullname: &str,
    host: &str,
    port: u16,
    txt: &[(&str, &str)],
) -> Result<LanEndpoint, DiscoveryError> {
    if !is_openmirror_service(service_type) {
        return Err(DiscoveryError::InvalidRecord(format!(
            "foreign service type: {service_type}"
        )));
    }
    let advertisement = LanAdvertisement::parse_txt(txt.iter().copied())?;
    let label = fullname
        .split("._openmirror")
        .next()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or(host);
    let endpoint = LanEndpoint {
        fingerprint_hex: advertisement.fingerprint_hex,
        label: label.to_string(),
        platform: advertisement.platform,
        capabilities: advertisement.capabilities,
        host: host.to_string(),
        port,
    };
    endpoint.validate()?;
    Ok(endpoint)
}

/// mdns-sd reports `_openmirror._tcp.local.`; the Android advertiser registers
/// `_openmirror._tcp.`. Both name the same service.
fn is_openmirror_service(service_type: &str) -> bool {
    let trimmed = service_type.trim_end_matches('.');
    trimmed == "_openmirror._tcp" || trimmed == "_openmirror._tcp.local"
}
