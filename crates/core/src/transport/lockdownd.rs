use idevice::lockdown::LockdownClient;
use idevice::provider::IdeviceProvider;
use idevice::usbmuxd::{UsbmuxdAddr, UsbmuxdConnection};
use idevice::IdeviceService;

use crate::error::TransportError;

/// iOS device info from lockdownd
#[derive(Debug, Clone)]
pub struct IosDevice {
    pub udid: String,
    pub name: String,
    pub product_type: String,
    pub product_version: String,
    pub build_version: String,
}

/// Connection result from lockdownd handshake
#[derive(Debug)]
pub struct LockdowndResult {
    pub device: IosDevice,
    pub service_port: u16,
    pub service_ssl: bool,
}

/// Perform lockdownd handshake with an iOS device via usbmuxd.
/// Returns device info and the service port for the requested service.
pub async fn lockdownd_handshake(service: &str) -> Result<LockdowndResult, TransportError> {
    let addr = UsbmuxdAddr::UnixSocket("/var/run/usbmuxd".into());
    let mut usbmuxd = UsbmuxdConnection::default()
        .await
        .map_err(|e| TransportError::Connection(format!("usbmuxd connect: {e}")))?;

    let devices = usbmuxd
        .get_devices()
        .await
        .map_err(|e| TransportError::Connection(format!("list devices: {e}")))?;

    let device = devices
        .into_iter()
        .next()
        .ok_or_else(|| TransportError::Connection("No iOS devices connected".into()))?;

    let provider = device.to_provider(addr, "openmirror");

    let mut lockdown = LockdownClient::connect(&provider)
        .await
        .map_err(|e| TransportError::Connection(format!("lockdownd connect: {e}")))?;

    // Get device info (log warnings for failed fetches, don't fail the handshake)
    let udid = match lockdown.get_value(Some("UniqueDeviceID"), None).await {
        Ok(v) => v.as_string().unwrap_or_default().to_string(),
        Err(e) => {
            tracing::warn!("[lockdownd] failed to get UDID: {e}");
            String::new()
        }
    };

    let name = match lockdown.get_value(Some("DeviceName"), None).await {
        Ok(v) => v.as_string().unwrap_or_default().to_string(),
        Err(e) => {
            tracing::warn!("[lockdownd] failed to get DeviceName: {e}");
            String::new()
        }
    };

    let product_type = match lockdown.get_value(Some("ProductType"), None).await {
        Ok(v) => v.as_string().unwrap_or_default().to_string(),
        Err(e) => {
            tracing::warn!("[lockdownd] failed to get ProductType: {e}");
            String::new()
        }
    };

    let product_version = match lockdown.get_value(Some("ProductVersion"), None).await {
        Ok(v) => v.as_string().unwrap_or_default().to_string(),
        Err(e) => {
            tracing::warn!("[lockdownd] failed to get ProductVersion: {e}");
            String::new()
        }
    };

    let build_version = match lockdown.get_value(Some("BuildVersion"), None).await {
        Ok(v) => v.as_string().unwrap_or_default().to_string(),
        Err(e) => {
            tracing::warn!("[lockdownd] failed to get BuildVersion: {e}");
            String::new()
        }
    };

    // Start session with pairing
    let pairing_file = provider
        .get_pairing_file()
        .await
        .map_err(|e| TransportError::Connection(format!("get pairing file: {e}")))?;

    lockdown
        .start_session(&pairing_file)
        .await
        .map_err(|e| TransportError::Connection(format!("start session: {e}")))?;

    // Start the requested service
    let (port, ssl) = lockdown
        .start_service(service)
        .await
        .map_err(|e| TransportError::Connection(format!("start service: {e}")))?;

    Ok(LockdowndResult {
        device: IosDevice {
            udid,
            name,
            product_type,
            product_version,
            build_version,
        },
        service_port: port,
        service_ssl: ssl,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ios_device_clone() {
        let device = IosDevice {
            udid: "test-udid-123".into(),
            name: "Test iPhone".into(),
            product_type: "iPhone14,2".into(),
            product_version: "16.0".into(),
            build_version: "20A362".into(),
        };

        let cloned = device.clone();
        assert_eq!(device.udid, cloned.udid);
        assert_eq!(device.name, cloned.name);
        assert_eq!(device.product_type, cloned.product_type);
        assert_eq!(device.product_version, cloned.product_version);
        assert_eq!(device.build_version, cloned.build_version);
    }

    #[test]
    fn test_lockdownd_result_debug() {
        let result = LockdowndResult {
            device: IosDevice {
                udid: "test".into(),
                name: "test".into(),
                product_type: "test".into(),
                product_version: "test".into(),
                build_version: "test".into(),
            },
            service_port: 62078,
            service_ssl: false,
        };

        let debug_str = format!("{:?}", result);
        assert!(debug_str.contains("62078"));
        assert!(debug_str.contains("false"));
    }
}
