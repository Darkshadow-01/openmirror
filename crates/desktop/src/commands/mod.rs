use std::collections::HashMap;
use std::sync::Arc;

use openmirror_core::protocol::control::TouchAction;
use openmirror_core::transport::adb;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::Emitter;
use tokio::sync::Mutex;
use tauri::State;

use crate::controls::input::{map_keycode, map_touch_coords};
use crate::render::{Renderer, ScaleMode};

use std::sync::atomic::{AtomicBool, Ordering};

static SESSION_ACTIVE: AtomicBool = AtomicBool::new(false);

pub struct SessionState {
    /// Track touch-down positions per pointer for tap vs swipe detection.
    pub touch_starts: Mutex<HashMap<(String, i32), (f32, f32)>>,
    /// Cache screen center per device serial: (center_x, center_y).
    pub screen_center: Mutex<HashMap<String, (f32, f32)>>,
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            touch_starts: Mutex::new(HashMap::new()),
            screen_center: Mutex::new(HashMap::new()),
        }
    }
}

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

#[tauri::command]
#[specta::specta]
pub async fn deploy_and_launch(serial: String, port: u16) -> Result<String, String> {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let apk = manifest_dir
        .join("../../android-server/server-apk/build/outputs/apk/debug/server-apk-debug.apk");
    if !apk.exists() {
        return Err(format!("APK not found at {}. Build: cd android-server && bash build-apk.sh", apk.display()));
    }
    adb::deploy_and_launch(&serial, &apk.to_string_lossy(), port)
        .await
        .map_err(|e| e.to_string())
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

#[tauri::command]
#[specta::specta]
pub async fn stop_session(
    serial: String,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    let mut starts = state.touch_starts.lock().await;
    starts.retain(|(s, _), _| s != &serial);
    let mut centers = state.screen_center.lock().await;
    centers.remove(&serial);
    Ok(())
}

#[derive(Deserialize, Type)]
pub struct TouchInput {
    pub action: String,
    pub x: f32,
    pub y: f32,
    pub pointer_id: i32,
    pub width: u32,
    pub height: u32,
    pub frame_w: u32,
    pub frame_h: u32,
}

#[tauri::command]
#[specta::specta]
pub async fn send_touch(
    serial: String,
    input: TouchInput,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    let action = match input.action.as_str() {
        "down" => TouchAction::Down,
        "up" => TouchAction::Up,
        "move" => TouchAction::Move,
        "cancel" => TouchAction::Cancel,
        _ => return Err("invalid touch action".into()),
    };

    let (dev_x, dev_y) = map_touch_coords(
        input.x, input.y,
        input.width, input.height,
        input.frame_w, input.frame_h,
        ScaleMode::Fit,
    );

    let key = (serial.clone(), input.pointer_id);
    let mut starts = state.touch_starts.lock().await;

    match action {
        TouchAction::Down => {
            starts.insert(key, (dev_x, dev_y));
            // Don't inject yet — wait for up to decide tap vs swipe
            Ok(())
        }
        TouchAction::Up => {
            if let Some((start_x, start_y)) = starts.remove(&key) {
                let dx = (dev_x - start_x).abs();
                let dy = (dev_y - start_y).abs();
                if dx < 10.0 && dy < 10.0 {
                    // Small movement → tap
                    adb::input_tap(&serial, dev_x, dev_y).await.map_err(|e| e.to_string())
                } else {
                    // Significant movement → swipe
                    adb::input_swipe(&serial, start_x, start_y, dev_x, dev_y, 200)
                        .await.map_err(|e| e.to_string())
                }
            } else {
                Ok(())
            }
        }
        TouchAction::Move | TouchAction::Cancel => Ok(()),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn send_key(
    serial: String,
    code: String,
    action: String,
    _state: State<'_, SessionState>,
) -> Result<(), String> {
    let keycode = map_keycode(&code).ok_or_else(|| format!("unmapped key: {code}"))?;

    // Only inject on key-down to avoid double-firing
    if action == "down" {
        adb::input_keyevent(&serial, keycode).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn send_scroll(
    serial: String,
    _hscroll: f32,
    vscroll: f32,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    // ADB has no direct scroll command — swipe at screen center as a substitute.
    let (center_x, center_y) = {
        let cache = state.screen_center.lock().await;
        cache.get(&serial).copied()
    }
    .unwrap_or((540.0, 1200.0));
    let distance = vscroll * 300.0;

    if distance.abs() > 5.0 {
        let start_y = center_y;
        let end_y = center_y - distance;
        adb::input_swipe(&serial, center_x, start_y, center_x, end_y, 200)
            .await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Query device screen resolution via `wm size`, return (center_x, center_y).
async fn get_screen_center(serial: &str) -> Result<(f32, f32), String> {
    let output = adb::shell(serial, "wm size")
        .await
        .map_err(|e| e.to_string())?;
    // Output looks like: "Physical size: 1080x2340"
    for line in output.lines() {
        if let Some(size) = line.strip_prefix("Physical size: ") {
            let parts: Vec<&str> = size.split('x').collect();
            if parts.len() == 2 {
                let w: f32 = parts[0].parse().map_err(|_| "bad width")?;
                let h: f32 = parts[1].parse().map_err(|_| "bad height")?;
                return Ok((w / 2.0, h / 2.0));
            }
        }
    }
    Err("could not parse screen size".into())
}

// ponytail: text event command omitted — add when frontend needs it

/// Deploy the APK, forward the ADB port, and launch the mirror service.
#[tauri::command]
#[specta::specta]
pub async fn forward_port(serial: String, port: u16) -> Result<(), String> {
    tracing::info!("[DEBUG-d1] forward_port called, serial={serial}, port={port}");
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    tracing::info!("[DEBUG-d1] manifest_dir={:?}", manifest_dir);
    let apk = manifest_dir
        .join("../../android-server/server-apk/build/outputs/apk/debug/server-apk-debug.apk");
    tracing::info!("[DEBUG-d1] apk_path={:?}, exists={}", apk, apk.exists());
    if !apk.exists() {
        return Err(format!("APK not found at {}. Build: cd android-server && bash build-apk.sh", apk.display()));
    }
    tracing::info!("[DEBUG-d1] calling deploy_and_launch...");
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


/// Encrypted video session with E2E encryption and control support.
/// Reads H.264 frames from the ADB-forwarded port via the encrypted transport.
/// Probes the connection first — the ADB TCP forward can succeed even when the
/// Android socket isn't ready (user hasn't granted permission yet). Only returns
/// `Ok` after receiving the first frame, so the frontend retry loop works correctly.
#[tauri::command]
#[specta::specta]
pub async fn start_raw_session(
    serial: String,
    port: u16,
    state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use std::time::Duration;
    use tokio::time::timeout;

    tracing::info!("[diag] start_raw_session called, port={port}");
    if SESSION_ACTIVE.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        tracing::warn!("[diag] start_raw_session: already active, returning early");
        return Ok(());
    }

    // Pre-cache screen center for scroll (one-time ADB call)
    if let Ok(c) = get_screen_center(&serial).await {
        state.screen_center.lock().await.insert(serial.clone(), c);
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let mut attempt = 0;
    let mut r: Arc<Renderer>;
    let session_id = uuid::Uuid::new_v4().to_string();
    macro_rules! release_guard {
        () => { SESSION_ACTIVE.store(false, Ordering::SeqCst); };
    }
    loop {
        attempt += 1;
        tracing::info!("[diag] attempt {attempt}: trying to connect to port {port}");
        let (mut reader, _writer, sas) = match openmirror_core::transport::encrypted_video::connect_and_split(port, &session_id).await {
            Ok(s) => {
                tracing::info!("[diag] attempt {attempt}: TCP connection established with encryption");
                s
            }
            Err(e) => {
                tracing::warn!("[diag] attempt {attempt}: TCP connect failed: {e}");
                if tokio::time::Instant::now() >= deadline {
                    release_guard!();
                    return Err(format!("timed out waiting for video stream (60s), last error: {e}"));
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        };

        r = renderer.inner().clone();

        // Emit SAS fingerprint to frontend for verification
        let _ = app.emit("session:fingerprint", &sas);

        tracing::info!("[diag] attempt {attempt}: waiting for first frame (5s timeout)");
        match timeout(Duration::from_secs(5), reader.read_frame()).await {
            Ok(Ok((seq, ts, width, height, _is_keyframe, data))) => {
                tracing::info!("[diag] attempt {attempt}: first frame received, seq={} ts={}", seq, ts);
                r.feed_nal(&data, width, height, ts)
                    .map_err(|e| { release_guard!(); format!("feed_nal: {e}") })?;
                // Keep writer alive to prevent TCP write-half from closing
                let _keep_writer_alive = _writer;
                // Reader consumed the first frame; spawn reader task with remaining data
                tauri::async_runtime::spawn(async move {
                    let _keep_writer = _keep_writer_alive; // move into task to keep alive
                    tracing::info!("[diag] reader task started");
                    loop {
                        let arrival_ms = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u64;
                        match reader.read_frame().await {
                            Ok((seq, ts, width, height, _is_keyframe, data)) => {
                                let capture_ms = ts / 1000;
                                let capture_to_arrival_ms = arrival_ms.saturating_sub(capture_ms);
                                tracing::trace!("[diag] frame seq={} ts={} capture_to_arrival={}ms", seq, ts, capture_to_arrival_ms);
                                if let Err(e) = r.feed_nal(&data, width, height, ts) {
                                    tracing::error!("[diag] feed_nal error: {e}");
                                }
                            }
                            Err(e) => {
                                tracing::error!("[diag] raw video read error: {e}");
                                break;
                            }
                        }
                    }
                    tracing::warn!("[diag] reader task ended");
                    release_guard!();
                });
                return Ok(());
            }
            Ok(Err(e)) => {
                tracing::warn!("[diag] attempt {attempt}: probe read failed (socket not ready?): {e}");
            }
            Err(_) => {
                tracing::warn!("[diag] attempt {attempt}: probe timed out (no frame in 5s)");
            }
        }

        if tokio::time::Instant::now() >= deadline {
            tracing::error!("[diag] timed out after {attempt} attempts");
            release_guard!();
            return Err("timed out waiting for video stream (60s)".into());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

// ── WiFi Discovery ──────────────────────────────────────────────────────

/// WiFi device info returned to frontend.
#[derive(Serialize, Type, Clone)]
pub struct WifiDevice {
    pub name: String,
    pub hostname: String,
    pub port: u16,
    pub addresses: Vec<String>,
}

/// Start mDNS discovery for WiFi devices.
/// Emits "wifi:device-found" and "wifi:device-lost" events.
#[tauri::command]
#[specta::specta]
pub async fn start_wifi_discovery(app: tauri::AppHandle) -> Result<(), String> {
    let daemon = openmirror_core::discovery::mdns::DiscoveryDaemon::new()
        .map_err(|e| e.to_string())?;

    let mut events = daemon.events();

    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            match event {
                openmirror_core::discovery::mdns::DiscoveryEvent::DeviceFound(device) => {
                    let wifi_device = WifiDevice {
                        name: device.name,
                        hostname: device.hostname,
                        port: device.port,
                        addresses: device.addresses,
                    };
                    let _ = app.emit("wifi:device-found", &wifi_device);
                }
                openmirror_core::discovery::mdns::DiscoveryEvent::DeviceLost(name) => {
                    let _ = app.emit("wifi:device-lost", &name);
                }
            }
        }
    });

    tracing::info!("[wifi] discovery started");
    Ok(())
}

/// Connect to a WiFi device via QUIC.
#[tauri::command]
#[specta::specta]
pub async fn connect_wifi(
    addr: String,
    _state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use std::time::Duration;
    use tokio::time::timeout;
    use openmirror_core::transport::Transport;

    tracing::info!("[wifi] connecting to {addr}");
    let mut transport = openmirror_core::transport::quic::QuicTransport::connect(&addr)
        .await
        .map_err(|e| e.to_string())?;

    tracing::info!("[wifi] connected, waiting for first frame");

    // Read first frame
    match timeout(Duration::from_secs(5), transport.read_video_frame()).await {
        Ok(Ok((_seq, _ts, width, height, _is_keyframe, data))) => {
            tracing::info!("[wifi] first frame: {width}x{height}");
            let r = renderer.inner().clone();
            r.feed_nal(&data, width, height, 0)
                .map_err(|e| e.to_string())?;

            // Spawn frame reader task
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match transport.read_video_frame().await {
                        Ok((_seq, _ts, width, height, _is_keyframe, data)) => {
                            if let Err(e) = r.feed_nal(&data, width, height, _ts) {
                                tracing::error!("[wifi] feed_nal error: {e}");
                            }
                        }
                        Err(e) => {
                            tracing::error!("[wifi] read error: {e}");
                            let _ = app_handle.emit("wifi:disconnected", &e.to_string());
                            break;
                        }
                    }
                }
            });

            Ok(())
        }
        Ok(Err(e)) => Err(format!("first frame error: {e}")),
        Err(_) => Err("timeout waiting for first frame".into()),
    }
}
