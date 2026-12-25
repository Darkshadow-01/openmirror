// Device discovery and deployment commands.

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, State};

use openmirror_core::transport::adb;

use super::{resolve_apk_path, SessionState};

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
    adb::forward(&serial, &format!("tcp:{port}"), &format!("tcp:{port}"))
        .await
        .map_err(|e| e.to_string())
}

/// Android 11+ wireless ADB bootstrap: pair with the phone's pairing code,
/// connect over TCP, and return the `adb` serial to feed to `forward_port`.
/// Nothing is persisted here; the pairing code is never logged.
#[tauri::command]
#[specta::specta]
pub async fn pair_wireless_device(
    host: String,
    pairing_port: u16,
    pairing_code: String,
    connect_port: u16,
) -> Result<String, String> {
    tracing::info!(
        "[wireless] pair {host} (pairing port {pairing_port}, connect port {connect_port})"
    );
    adb::wireless_bootstrap(&host, pairing_port, &pairing_code, connect_port)
        .await
        .map_err(|e| e.to_string())
}

/// Deploy the APK, forward the ADB port, and launch the mirror service.
#[tauri::command]
#[specta::specta]
pub async fn forward_port(
    serial: String,
    port: u16,
    state: State<'_, SessionState>,
    app: AppHandle,
) -> Result<(), String> {
    tracing::info!("[DEBUG-d1] forward_port called, serial={serial}, port={port}");
    let resource_dir = app.path().resource_dir().ok();
    let apk = resolve_apk_path(resource_dir.as_deref())?;
    tracing::info!("[DEBUG-d1] apk_path={:?}", apk);
    let mut injector = state.injector_child.lock().await;
    if let Some(mut old) = injector.take() {
        let _ = old.start_kill();
        let _ = old.wait().await;
    }
    match adb::deploy_and_launch(&serial, &apk.to_string_lossy(), port).await {
        Ok(child) => {
            tracing::info!("[DEBUG-d1] deploy_and_launch OK (injector helper running)");
            *injector = Some(child);
            Ok(())
        }
        Err(e) => {
            tracing::error!("[DEBUG-d1] deploy_and_launch failed: {e}");
            Err(e.to_string())
        }
    }
}
