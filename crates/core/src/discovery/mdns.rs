use std::collections::HashMap;

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::sync::mpsc;

use crate::error::TransportError;

pub const SERVICE_TYPE: &str = "_openmirror._tcp.local";

/// A discovered device on the network.
#[derive(Debug, Clone)]
pub struct DiscoveredDevice {
    pub name: String,
    pub hostname: String,
    pub port: u16,
    pub addresses: Vec<String>,
    pub properties: HashMap<String, String>,
}

/// mDNS discovery daemon — listens for OpenMirror devices on the local network.
pub struct DiscoveryDaemon {
    mdns: ServiceDaemon,
    watcher: mdns_sd::Receiver<ServiceEvent>,
}

impl DiscoveryDaemon {
    /// Start the mDNS discovery daemon.
    pub fn new() -> Result<Self, TransportError> {
        let mdns = ServiceDaemon::new()
            .map_err(|e| TransportError::Connection(format!("mdns daemon: {e}")))?;

        let watcher = mdns
            .browse(SERVICE_TYPE)
            .map_err(|e| TransportError::Connection(format!("mdns browse: {e}")))?;

        tracing::info!("[mdns] discovery daemon started");

        Ok(Self { mdns, watcher })
    }

    /// Return a channel receiver that emits device events.
    pub fn events(&self) -> mpsc::Receiver<DiscoveryEvent> {
        let (tx, rx) = mpsc::channel(32);
        let watcher = self.watcher.clone();

        tokio::spawn(async move {
            while let Ok(event) = watcher.recv() {
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let device = service_info_to_device(&info);
                        tracing::info!("[mdns] device resolved: {}", device.name);
                        if tx.send(DiscoveryEvent::DeviceFound(device)).await.is_err() {
                            break;
                        }
                    }
                    ServiceEvent::ServiceRemoved(name, _) => {
                        tracing::info!("[mdns] device removed: {name}");
                        if tx.send(DiscoveryEvent::DeviceLost(name)).await.is_err() {
                            break;
                        }
                    }
                    ServiceEvent::ServiceFound(name, _) => {
                        tracing::debug!("[mdns] device found: {name}");
                    }
                    _ => {}
                }
            }
        });

        rx
    }

    /// Stop the discovery daemon.
    pub fn stop(&self) -> Result<(), TransportError> {
        self.mdns
            .stop_browse(SERVICE_TYPE)
            .map_err(|e| TransportError::Connection(format!("mdns stop: {e}")))?;
        tracing::info!("[mdns] discovery stopped");
        Ok(())
    }
}

/// Events from the mDNS discovery daemon.
#[derive(Debug)]
pub enum DiscoveryEvent {
    DeviceFound(DiscoveredDevice),
    DeviceLost(String),
}

impl DiscoveredDevice {
    /// Check if this device is iOS (read-only mode).
    pub fn is_ios_readonly(&self) -> bool {
        self.properties
            .get("caps")
            .map(|caps| caps.contains("ios-ro"))
            .unwrap_or(false)
    }

    /// Get the device capabilities.
    pub fn capabilities(&self) -> &str {
        self.properties
            .get("caps")
            .map(|s| s.as_str())
            .unwrap_or("")
    }
}

fn service_info_to_device(info: &ServiceInfo) -> DiscoveredDevice {
    let properties: HashMap<String, String> = info
        .get_properties()
        .iter()
        .map(|p| (p.key().to_string(), p.val_str().to_string()))
        .collect();

    let addresses: Vec<String> = info
        .get_addresses()
        .iter()
        .map(|addr| addr.to_string())
        .collect();

    DiscoveredDevice {
        name: info.get_fullname().to_string(),
        hostname: info.get_hostname().to_string(),
        port: info.get_port(),
        addresses,
        properties,
    }
}
