//! LAN endpoint discovery: local address selection and mDNS service advertisement.

use std::net::Ipv4Addr;

use if_addrs::{get_if_addrs, IfAddr};
use mdns_sd::{ServiceDaemon, ServiceInfo};
use openmirror_core::crypto::keypair::PublicKey;
use openmirror_core::trust::Endpoint;

pub const SERVICE_TYPE: &str = "_openmirror._tcp.local.";

pub fn local_ipv4() -> Ipv4Addr {
    let mut fallback = None;
    if let Ok(interfaces) = get_if_addrs() {
        for interface in interfaces {
            if interface.is_loopback() {
                continue;
            }
            if let IfAddr::V4(v4) = interface.addr {
                if !v4.ip.is_link_local() {
                    return v4.ip;
                }
                if fallback.is_none() {
                    fallback = Some(v4.ip);
                }
            }
        }
    }
    fallback.unwrap_or(Ipv4Addr::LOCALHOST)
}

pub fn service_info(
    endpoint: &Endpoint,
    host_public_key: &PublicKey,
) -> Result<ServiceInfo, mdns_sd::Error> {
    let short: String = host_public_key.as_bytes()[..4]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let instance = format!("OpenMirror-{short}");
    let host_name = format!("openmirror-{short}.local.");
    let port = endpoint.port.to_string();
    let identity = host_public_key.to_base64url();
    let properties = [
        ("version", "1"),
        ("protocol", "v1"),
        ("identity", identity.as_str()),
        ("address", endpoint.address.as_str()),
        ("port", port.as_str()),
    ];
    let info = ServiceInfo::new(
        SERVICE_TYPE,
        &instance,
        &host_name,
        endpoint.address.as_str(),
        endpoint.port,
        &properties[..],
    )?;
    Ok(info.enable_addr_auto())
}

pub struct Advertisement {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Advertisement {
    pub fn start(endpoint: &Endpoint, host_public_key: &PublicKey) -> Result<Self, String> {
        let info = service_info(endpoint, host_public_key).map_err(|e| e.to_string())?;
        let fullname = info.get_fullname().to_string();
        let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
        daemon.register(info).map_err(|e| e.to_string())?;
        Ok(Self { daemon, fullname })
    }
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmirror_core::crypto::keypair::KeyPair;

    #[test]
    fn service_info_advertises_endpoint_and_protocol() {
        let endpoint = Endpoint {
            address: "192.168.1.20".into(),
            port: 47654,
        };
        let key = KeyPair::generate().public();
        let info = service_info(&endpoint, &key).unwrap();
        assert_eq!(info.get_type(), SERVICE_TYPE);
        assert_eq!(info.get_port(), 47654);
        assert_eq!(info.get_property_val_str("version"), Some("1"));
        assert_eq!(info.get_property_val_str("protocol"), Some("v1"));
        assert_eq!(info.get_property_val_str("address"), Some("192.168.1.20"));
        assert_eq!(info.get_property_val_str("port"), Some("47654"));
        assert_eq!(
            info.get_property_val_str("identity"),
            Some(key.to_base64url().as_str())
        );
        assert_eq!(
            PublicKey::from_base64url(info.get_property_val_str("identity").unwrap()).unwrap(),
            key
        );
        assert!(info.get_fullname().starts_with("OpenMirror-"));
    }
}
