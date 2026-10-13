// Device discovery and deployment commands.

use serde::Serialize;
use specta::Type;

use openmirror_core::transport::adb;

use super::resolve_apk_path;

#[derive(Serialize, Type)]
pub struct DeviceInfo {
    pub serial: String,
    pub state: String,
}

#[tauri::command]
#[specta::specta]
pub async fn list_devices() -> Result<Vec<DeviceInfo>, String> {
    let devices = adb::list_devices().await.map_err(|e| e.to_string())?;
    Ok(devices
        .into_iter()
        .map(|d| DeviceInfo {
            serial: d.serial,
            state: d.state,
        })
        .collect())
}

#[derive(Serialize, Type)]
pub struct IosDeviceInfo {
    pub device_id: u32,
    pub serial: String,
    pub product_id: u32,
}

#[tauri::command]
#[specta::specta]
pub async fn list_ios_devices() -> Result<Vec<IosDeviceInfo>, String> {
    // usbmuxd (Unix sockets) is unavailable on Windows — core gates the
    // module behind cfg(unix). Surface why instead of failing to compile.
    #[cfg(not(unix))]
    {
        return Err("iOS USB discovery requires usbmuxd (macOS/Linux only)".into());
    }

    #[cfg(unix)]
    {
        use openmirror_core::transport::usbmuxd::UsbmuxdClient;

        let mut client = UsbmuxdClient::new();
        client.connect().await.map_err(|e| e.to_string())?;
        let devices = client.list_devices().await.map_err(|e| e.to_string())?;
        Ok(devices
            .into_iter()
            .map(|d| IosDeviceInfo {
                device_id: d.device_id,
                serial: d.serial,
                product_id: d.product_id,
            })
            .collect())
    }
}

#[derive(Serialize, Type)]
pub struct AppInfo {
    pub version: String,
    pub platform: String,
}

#[tauri::command]
#[specta::specta]
pub fn get_app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS.to_string(),
    }
}

/// Re-establish an existing port forward WITHOUT deploying or relaunching the
/// device app (G4 auto-pause resume): after a pause the service is still
/// running on the phone — only the adb forward was removed — so resume must
/// not force-stop it or re-prompt for screen-recording consent.
#[tauri::command]
#[specta::specta]
pub async fn establish_forward(serial: String, port: u16) -> Result<(), String> {
    tracing::info!("[session] establish_forward {serial}:{port}");
    adb::forward(&format!("tcp:{port}"), &format!("tcp:{port}"))
        .await
        .map_err(|e| e.to_string())
}

/// Deploy the APK, forward the ADB port, and launch the mirror service.
#[tauri::command]
#[specta::specta]
pub async fn forward_port(serial: String, port: u16) -> Result<(), String> {
    tracing::info!("[DEBUG-d1] forward_port called, serial={serial}, port={port}");
    let apk = resolve_apk_path()?;
    tracing::info!("[DEBUG-d1] apk_path={:?}", apk);
    match adb::deploy_and_launch(&serial, &apk.to_string_lossy(), port).await {
        Ok(out) => {
            tracing::info!("[DEBUG-d1] deploy_and_launch OK: {out}");
            Ok(())
        }
        Err(e) => {
            tracing::error!("[DEBUG-d1] deploy_and_launch failed: {e}");
            Err(e.to_string())
        }
    }
}
