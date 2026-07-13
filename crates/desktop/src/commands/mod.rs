use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use openmirror_core::protocol::control::TouchAction;
use openmirror_core::transport::adb;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::Emitter;
use tauri::State;
use tokio::sync::Mutex;

use crate::controls::input::{map_keycode, map_touch_coords};
use crate::db::Database;
use crate::recording::Recorder;
use crate::render::{Renderer, ScaleMode};

use std::sync::atomic::{AtomicBool, Ordering};

static SESSION_ACTIVE: AtomicBool = AtomicBool::new(false);

pub struct RecordingState {
    pub recorder: Mutex<Option<Recorder>>,
}

pub struct DatabaseState {
    pub db: Mutex<Option<Database>>,
}

pub struct WifiDiscoveryState {
    pub daemon: Mutex<Option<openmirror_core::discovery::mdns::DiscoveryDaemon>>,
    /// Cache of discovered WiFi devices: serial (mDNS name) → "host:port"
    pub device_cache: Arc<Mutex<HashMap<String, String>>>,
}

pub struct SessionState {
    /// Track touch-down positions per pointer for tap vs swipe detection.
    pub touch_starts: Mutex<HashMap<(String, i32), (f32, f32)>>,
    /// Cached device resolution (width, height) from `adb shell wm size`.
    pub resolution: Mutex<Option<(u32, u32)>>,
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            touch_starts: Mutex::new(HashMap::new()),
            resolution: Mutex::new(None),
        }
    }

    pub async fn set_resolution(&self, w: u32, h: u32) {
        *self.resolution.lock().await = Some((w, h));
    }

    pub async fn get_resolution(&self) -> Option<(u32, u32)> {
        *self.resolution.lock().await
    }
}

impl RecordingState {
    pub fn new() -> Self {
        Self {
            recorder: Mutex::new(None),
        }
    }
}

impl DatabaseState {
    pub fn new() -> Self {
        Self {
            db: Mutex::new(None),
        }
    }

    pub async fn init(&self) -> Result<(), String> {
        let db = Database::new().await?;
        let mut db_lock = self.db.lock().await;
        *db_lock = Some(db);
        Ok(())
    }
}

impl WifiDiscoveryState {
    pub fn new() -> Self {
        Self {
            daemon: Mutex::new(None),
            device_cache: Arc::new(Mutex::new(HashMap::new())),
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

#[derive(Serialize, Type)]
pub struct IosDeviceInfo {
    pub device_id: u32,
    pub serial: String,
    pub product_id: u32,
}

#[tauri::command]
#[specta::specta]
pub async fn list_ios_devices() -> Result<Vec<IosDeviceInfo>, String> {
    use openmirror_core::transport::usbmuxd::UsbmuxdClient;

    let mut client = UsbmuxdClient::new();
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

#[tauri::command]
#[specta::specta]
pub async fn deploy_and_launch(serial: String, port: u16) -> Result<String, String> {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let apk = manifest_dir
        .join("../../android-server/server-apk/build/outputs/apk/debug/server-apk-debug.apk");
    if !apk.exists() {
        return Err(format!(
            "APK not found at {}. Build: cd android-server && bash build-apk.sh",
            apk.display()
        ));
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
pub async fn stop_session(serial: String, state: State<'_, SessionState>) -> Result<(), String> {
    // Clean up touch tracking
    let mut starts = state.touch_starts.lock().await;
    starts.retain(|(s, _), _| s != &serial);

    // Mark session as inactive
    SESSION_ACTIVE.store(false, Ordering::SeqCst);

    tracing::info!("[session] stopped for {serial}");
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn start_recording(
    output_path: String,
    state: State<'_, Arc<RecordingState>>,
) -> Result<(), String> {
    let mut recorder_lock = state.recorder.lock().await;
    if recorder_lock.is_some() {
        return Err("Already recording".into());
    }

    let mut recorder = Recorder::new(PathBuf::from(&output_path));
    recorder.start().await?;
    *recorder_lock = Some(recorder);

    tracing::info!("[recording] started: {output_path}");
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn stop_recording(state: State<'_, Arc<RecordingState>>) -> Result<String, String> {
    let mut recorder_lock = state.recorder.lock().await;
    if let Some(mut recorder) = recorder_lock.take() {
        recorder.stop().await?;
        let path = recorder.output_path().to_string_lossy().to_string();
        tracing::info!("[recording] stopped: {path}");
        Ok(path)
    } else {
        Err("Not recording".into())
    }
}

/// Write a frame to the active recorder if recording is in progress.
/// This is called from the frame reader loop.
pub async fn write_frame_to_recorder(data: &[u8], state: &RecordingState) {
    let mut recorder_lock = state.recorder.lock().await;
    if let Some(recorder) = recorder_lock.as_mut() {
        if let Err(e) = recorder.write_frame(data).await {
            tracing::error!("[recorder] write error: {e}");
        }
    }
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
        input.x,
        input.y,
        input.width,
        input.height,
        input.frame_w,
        input.frame_h,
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
                    adb::input_tap(&serial, dev_x, dev_y)
                        .await
                        .map_err(|e| e.to_string())
                } else {
                    // Significant movement → swipe
                    adb::input_swipe(&serial, start_x, start_y, dev_x, dev_y, 200)
                        .await
                        .map_err(|e| e.to_string())
                }
            } else {
                Ok(())
            }
        }
        TouchAction::Move => Ok(()),
        TouchAction::Cancel => {
            starts.remove(&key);
            Ok(())
        }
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
        adb::input_keyevent(&serial, keycode)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn send_scroll(
    serial: String,
    hscroll: f32,
    vscroll: f32,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    // ADB has no direct scroll command — swipe at screen center as a substitute.
    let (w, h) = state
        .get_resolution()
        .await
        .ok_or("device resolution not cached — session may not have started")?;
    let center_x = w as f32 / 2.0;
    let center_y = h as f32 / 2.0;

    // Vertical scroll
    let vdist = vscroll * 3.0;
    if vdist.abs() > 5.0 {
        adb::input_swipe(&serial, center_x, center_y, center_x, center_y - vdist, 200)
            .await
            .map_err(|e| e.to_string())?;
    }

    // Horizontal scroll (two-finger swipe left/right → back/forward)
    let hdist = hscroll * 3.0;
    if hdist.abs() > 5.0 {
        adb::input_swipe(&serial, center_x, center_y, center_x - hdist, center_y, 200)
            .await
            .map_err(|e| e.to_string())?;
    }

    Ok(())
}

// ponytail: text event command omitted — add when frontend needs it

#[tauri::command]
#[specta::specta]
pub async fn send_rotate(
    serial: String,
    rotation: i32,
    _state: State<'_, SessionState>,
) -> Result<(), String> {
    adb::set_rotation(&serial, rotation)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn take_screenshot(
    _serial: String,
    renderer: State<'_, Arc<Renderer>>,
) -> Result<Vec<u8>, String> {
    renderer.screenshot().await
}

/// iOS USB session: lockdownd handshake → port-forward → encrypted video.
/// The iOS device runs a QUIC server on a forwarded port; we connect via
/// encrypted_video transport (same as Android WiFi path).
#[tauri::command]
#[specta::specta]
pub async fn start_ios_usb_session(
    device_id: u32,
    _state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    recording_state: State<'_, Arc<RecordingState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use std::time::Duration;
    use tokio::time::timeout;

    if SESSION_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("session already active".into());
    }

    let session_id = uuid::Uuid::new_v4().to_string();
    macro_rules! release_guard {
        () => {
            SESSION_ACTIVE.store(false, Ordering::SeqCst);
        };
    }

    // Step 1: lockdownd handshake — pair, start service
    tracing::info!("[ios-usb] starting lockdownd handshake for device {device_id}");
    let handshake =
        openmirror_core::transport::lockdownd::lockdownd_handshake("com.apple.mobile.MCInstall")
            .await
            .map_err(|e| {
                release_guard!();
                format!("lockdownd handshake failed: {e}")
            })?;

    tracing::info!(
        "[ios-usb] device: {} ({}, {})",
        handshake.device.name,
        handshake.device.product_type,
        handshake.device.product_version
    );

    // Step 2: port-forward — forward a local port to the device's service port
    let local_port = 17100; // iOS video port
    let device_port = handshake.service_port;
    tracing::info!("[ios-usb] port forward: localhost:{local_port} -> device:{device_port}");

    // Start port-forwarding in background
    let mut forwarder_client = openmirror_core::transport::usbmuxd::UsbmuxdClient::new();
    forwarder_client.connect().await.map_err(|e| {
        release_guard!();
        format!("usbmuxd connect for forward: {e}")
    })?;

    // Spawn port forwarder task
    let forwarder_handle = tokio::spawn(async move {
        if let Err(e) = forwarder_client
            .port_forward(device_id, device_port, local_port)
            .await
        {
            tracing::error!("[ios-usb] port forward error: {e}");
        }
    });

    // Step 3: connect to forwarded port via encrypted video transport
    tracing::info!("[ios-usb] connecting to forwarded port {local_port}");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut attempt = 0;
    let mut reader;
    let _writer;

    loop {
        attempt += 1;
        match openmirror_core::transport::encrypted_video::connect_and_split(
            local_port,
            &session_id,
        )
        .await
        {
            Ok((r, w, sas)) => {
                reader = r;
                _writer = w;
                let _ = app.emit("session:fingerprint", &sas);
                break;
            }
            Err(e) => {
                if tokio::time::Instant::now() >= deadline {
                    release_guard!();
                    forwarder_handle.abort();
                    return Err(format!("timed out connecting to iOS video stream: {e}"));
                }
                let backoff = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                continue;
            }
        }
    }

    // Step 4: probe for first frame
    tracing::info!("[ios-usb] waiting for first frame");
    match timeout(Duration::from_secs(5), reader.read_frame()).await {
        Ok(Ok((seq, ts, width, height, _is_keyframe, data))) => {
            tracing::info!("[ios-usb] first frame: {width}x{height} seq={seq}");
            let r = renderer.inner().clone();
            r.feed_nal(&data, width, height, ts).map_err(|e| {
                release_guard!();
                format!("feed_nal: {e}")
            })?;

            // Cache resolution (iOS doesn't have adb wm size, use frame dims)
            _state.set_resolution(width, height).await;

            // Spawn reader task
            let recording_state_clone: Arc<RecordingState> = recording_state.inner().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match reader.read_frame().await {
                        Ok((_seq, ts, width, height, _is_keyframe, data)) => {
                            if let Err(e) = r.feed_nal(&data, width, height, ts) {
                                tracing::error!("[ios-usb] feed_nal error: {e}");
                            }
                            write_frame_to_recorder(&data, &recording_state_clone).await;
                        }
                        Err(e) => {
                            tracing::error!("[ios-usb] read error: {e}");
                            break;
                        }
                    }
                }
                release_guard!();
                forwarder_handle.abort();
            });

            Ok(())
        }
        Ok(Err(e)) => {
            release_guard!();
            forwarder_handle.abort();
            Err(format!("first frame error: {e}"))
        }
        Err(_) => {
            release_guard!();
            forwarder_handle.abort();
            Err("timeout waiting for first frame".into())
        }
    }
}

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
        return Err(format!(
            "APK not found at {}. Build: cd android-server && bash build-apk.sh",
            apk.display()
        ));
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
    _state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
    recording_state: State<'_, Arc<RecordingState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use std::time::Duration;
    use tokio::time::timeout;

    tracing::info!("[diag] start_raw_session called, port={port}");
    if SESSION_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        tracing::warn!("[diag] start_raw_session: already active, returning early");
        return Ok(());
    }
    // ponytail: 120s deadline — user may need time to grant permission on phone
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let mut attempt = 0;
    let mut r: Arc<Renderer>;
    let session_id = uuid::Uuid::new_v4().to_string();
    macro_rules! release_guard {
        () => {
            SESSION_ACTIVE.store(false, Ordering::SeqCst);
        };
    }
    loop {
        attempt += 1;
        tracing::info!("[diag] attempt {attempt}: trying to connect to port {port}");
        let (mut reader, _writer, sas) =
            match openmirror_core::transport::encrypted_video::connect_and_split(port, &session_id)
                .await
            {
                Ok(s) => {
                    tracing::info!(
                        "[diag] attempt {attempt}: TCP connection established with encryption"
                    );
                    s
                }
                Err(e) => {
                    tracing::warn!("[diag] attempt {attempt}: TCP connect failed: {e}");
                    if tokio::time::Instant::now() >= deadline {
                        release_guard!();
                        return Err(format!(
                            "timed out waiting for video stream (120s), last error: {e}"
                        ));
                    }
                    // ponytail: exponential backoff — 1s, 2s, 4s, capped at 4s
                    let backoff_secs = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                    continue;
                }
            };

        r = renderer.inner().clone();

        // Emit SAS fingerprint to frontend for verification
        let _ = app.emit("session:fingerprint", &sas);

        tracing::info!("[diag] attempt {attempt}: waiting for first frame (5s timeout)");
        match timeout(Duration::from_secs(5), reader.read_frame()).await {
            Ok(Ok((seq, ts, width, height, _is_keyframe, data))) => {
                tracing::info!(
                    "[diag] attempt {attempt}: first frame received, seq={} ts={}",
                    seq,
                    ts
                );
                r.feed_nal(&data, width, height, ts).map_err(|e| {
                    release_guard!();
                    format!("feed_nal: {e}")
                })?;
                // Keep writer alive to prevent TCP write-half from closing
                let _keep_writer_alive = _writer;

                // Query and cache device resolution for scroll calculations
                match adb::get_device_resolution(&serial).await {
                    Ok((w, h)) => {
                        tracing::info!("[diag] device resolution: {w}x{h}");
                        _state.set_resolution(w, h).await;
                    }
                    Err(e) => {
                        tracing::warn!("[diag] failed to query device resolution: {e}");
                        release_guard!();
                        return Err(format!("failed to query device resolution: {e}"));
                    }
                }

                // Reader consumed the first frame; spawn reader task with remaining data
                let recording_state_clone: Arc<RecordingState> = recording_state.inner().clone();
                tauri::async_runtime::spawn(async move {
                    let _keep_writer = _keep_writer_alive; // move into task to keep alive
                    tracing::info!("[diag] reader task started");
                    let mut frame_count: u64 = 0;
                    loop {
                        let _arrival_ms = std::time::UNIX_EPOCH
                            .elapsed()
                            .unwrap_or_default()
                            .as_millis() as u64;
                        match reader.read_frame().await {
                            Ok((seq, ts, width, height, _is_keyframe, data)) => {
                                frame_count += 1;
                                if frame_count <= 5 || frame_count.is_multiple_of(60) {
                                    tracing::info!(
                                        "[diag] reader frame #{frame_count} seq={seq} size={} len={}",
                                        data.len(),
                                        width * height
                                    );
                                }
                                if let Err(e) = r.feed_nal(&data, width, height, ts) {
                                    tracing::error!("[diag] feed_nal error: {e}");
                                }
                                // Write frame to recorder if recording is active
                                write_frame_to_recorder(&data, &recording_state_clone).await;
                            }
                            Err(e) => {
                                tracing::error!("[diag] raw video read error: {e}");
                                break;
                            }
                        }
                    }
                    tracing::warn!("[diag] reader task ended after {frame_count} frames");
                    release_guard!();
                });
                return Ok(());
            }
            Ok(Err(e)) => {
                tracing::warn!(
                    "[diag] attempt {attempt}: probe read failed (socket not ready?): {e}"
                );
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
/// Populates `WifiDiscoveryState.device_cache` with serial → addr mapping.
#[tauri::command]
#[specta::specta]
pub async fn start_wifi_discovery(
    app: tauri::AppHandle,
    state: State<'_, WifiDiscoveryState>,
) -> Result<(), String> {
    // Stop any existing discovery first
    if let Some(existing) = state.daemon.lock().await.take() {
        let _ = existing.stop();
    }

    let daemon =
        openmirror_core::discovery::mdns::DiscoveryDaemon::new().map_err(|e| e.to_string())?;

    let mut events = daemon.events();

    // Store the daemon handle for later cleanup
    *state.daemon.lock().await = Some(daemon);

    // Clone cache Arc for the event loop
    let cache = state.device_cache.clone();

    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            match event {
                openmirror_core::discovery::mdns::DiscoveryEvent::DeviceFound(device) => {
                    // Populate address cache: use first address as "host:port"
                    if let Some(addr) = device.addresses.first() {
                        let key = device.name.clone();
                        let value = format!("{}:{}", addr, device.port);
                        cache.lock().await.insert(key, value);
                    }

                    let wifi_device = WifiDevice {
                        name: device.name,
                        hostname: device.hostname,
                        port: device.port,
                        addresses: device.addresses,
                    };
                    let _ = app.emit("wifi:device-found", &wifi_device);
                }
                openmirror_core::discovery::mdns::DiscoveryEvent::DeviceLost(name) => {
                    cache.lock().await.remove(&name);
                    let _ = app.emit("wifi:device-lost", &name);
                }
            }
        }
    });

    tracing::info!("[wifi] discovery started");
    Ok(())
}

/// Stop mDNS discovery and clear device cache.
#[tauri::command]
#[specta::specta]
pub async fn stop_wifi_discovery(state: State<'_, WifiDiscoveryState>) -> Result<(), String> {
    if let Some(daemon) = state.daemon.lock().await.take() {
        daemon.stop().map_err(|e| e.to_string())?;
    }
    state.device_cache.lock().await.clear();
    tracing::info!("[wifi] discovery stopped");
    Ok(())
}

/// Connect to a WiFi device via QUIC.
/// Accepts a serial (mDNS name), resolves address from discovery cache.
#[tauri::command]
#[specta::specta]
pub async fn connect_wifi(
    serial: String,
    state: State<'_, SessionState>,
    wifi_state: State<'_, WifiDiscoveryState>,
    renderer: State<'_, Arc<Renderer>>,
    recording_state: State<'_, Arc<RecordingState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use openmirror_core::transport::Transport;
    use std::time::Duration;
    use tokio::time::timeout;

    if SESSION_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("session already active".into());
    }

    macro_rules! release_guard {
        () => {
            SESSION_ACTIVE.store(false, Ordering::SeqCst);
        };
    }

    // Look up address from cache
    let addr = wifi_state
        .device_cache
        .lock()
        .await
        .get(&serial)
        .cloned()
        .ok_or_else(|| {
            release_guard!();
            format!("device '{serial}' not found in discovery cache — is WiFi discovery running?")
        })?;

    // Connect with exponential backoff (1s, 2s, 4s, capped at 4s)
    tracing::info!("[wifi] connecting to {serial} at {addr}");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut attempt = 0;
    let mut transport;
    loop {
        attempt += 1;
        match openmirror_core::transport::quic::QuicTransport::connect(&addr).await {
            Ok(t) => {
                transport = t;
                break;
            }
            Err(e) => {
                if tokio::time::Instant::now() >= deadline {
                    release_guard!();
                    return Err(format!("QUIC connect failed after {attempt} attempts: {e}"));
                }
                let backoff = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
                tracing::warn!(
                    "[wifi] attempt {attempt}: QUIC connect failed: {e}, retrying in {backoff}s"
                );
                tokio::time::sleep(Duration::from_secs(backoff)).await;
            }
        }
    }

    tracing::info!("[wifi] connected, waiting for first frame");

    // Emit SAS fingerprint — QUIC uses TLS 1.3 cert pinning, so we emit a
    // placeholder SAS to satisfy the frontend SecurityPanel. The actual trust
    // anchor is the pinned certificate in ~/.openmirror/known_hosts.
    let sas = format!("wifi-{}", &serial[..serial.len().min(16)]);
    let _ = app.emit("session:fingerprint", &sas);

    // Read first frame
    match timeout(Duration::from_secs(5), transport.read_video_frame()).await {
        Ok(Ok((_seq, _ts, width, height, _is_keyframe, data))) => {
            tracing::info!("[wifi] first frame: {width}x{height}");
            let r = renderer.inner().clone();
            r.feed_nal(&data, width, height, 0).map_err(|e| {
                release_guard!();
                format!("feed_nal: {e}")
            })?;

            // Cache resolution from first frame
            state.set_resolution(width, height).await;
            let _ = app.emit(
                "session:resolution",
                serde_json::json!({ "width": width, "height": height }),
            );

            // Spawn frame reader task
            let recording_state_clone: Arc<RecordingState> = recording_state.inner().clone();
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match transport.read_video_frame().await {
                        Ok((_seq, _ts, width, height, _is_keyframe, data)) => {
                            if let Err(e) = r.feed_nal(&data, width, height, _ts) {
                                tracing::error!("[wifi] feed_nal error: {e}");
                            }
                            write_frame_to_recorder(&data, &recording_state_clone).await;
                        }
                        Err(e) => {
                            tracing::error!("[wifi] read error: {e}");
                            let _ = app_handle.emit("wifi:disconnected", &e.to_string());
                            break;
                        }
                    }
                }
                release_guard!();
            });

            Ok(())
        }
        Ok(Err(e)) => {
            release_guard!();
            Err(format!("first frame error: {e}"))
        }
        Err(_) => {
            release_guard!();
            Err("timeout waiting for first frame".into())
        }
    }
}

#[derive(Serialize, Type)]
pub struct SessionInfo {
    pub id: i64,
    pub device_serial: String,
    pub device_name: String,
    pub transport: String,
    pub connected_at: Option<String>,
    pub disconnected_at: Option<String>,
    pub bytes_received: Option<i64>,
    pub frames_received: Option<i64>,
}

#[tauri::command]
#[specta::specta]
pub async fn get_recent_sessions(
    limit: i64,
    state: State<'_, Arc<DatabaseState>>,
) -> Result<Vec<SessionInfo>, String> {
    let db_lock = state.db.lock().await;
    if let Some(db) = db_lock.as_ref() {
        let sessions = db.get_recent_sessions(limit).await?;
        Ok(sessions
            .into_iter()
            .map(|s| SessionInfo {
                id: s.id,
                device_serial: s.device_serial,
                device_name: s.device_name,
                transport: s.transport,
                connected_at: s.connected_at,
                disconnected_at: s.disconnected_at,
                bytes_received: s.bytes_received,
                frames_received: s.frames_received,
            })
            .collect())
    } else {
        Err("Database not initialized".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_backoff_calculation() {
        // Verify backoff progression: 1s, 2s, 4s, 4s, 4s (capped at 4s)
        let cases = [(1, 1), (2, 2), (3, 4), (4, 4), (5, 4)];
        for (attempt, expected) in cases {
            let backoff = std::cmp::min(1u64 << ((attempt - 1).min(2) as u32), 4);
            assert_eq!(
                backoff, expected,
                "attempt {attempt}: expected {expected}s, got {backoff}s"
            );
        }
    }

    #[tokio::test]
    async fn test_wifi_device_cache_insert_and_remove() {
        let state = WifiDiscoveryState::new();

        // Insert a device
        state.device_cache.lock().await.insert(
            "OpenMirror-Pixel8".to_string(),
            "192.168.1.5:7200".to_string(),
        );

        // Verify lookup
        let addr = state
            .device_cache
            .lock()
            .await
            .get("OpenMirror-Pixel8")
            .cloned();
        assert_eq!(addr, Some("192.168.1.5:7200".to_string()));

        // Remove device
        state.device_cache.lock().await.remove("OpenMirror-Pixel8");
        let addr = state
            .device_cache
            .lock()
            .await
            .get("OpenMirror-Pixel8")
            .cloned();
        assert_eq!(addr, None);
    }

    #[tokio::test]
    async fn test_wifi_device_cache_clear() {
        let state = WifiDiscoveryState::new();

        // Insert multiple devices
        {
            let mut cache = state.device_cache.lock().await;
            cache.insert("device1".to_string(), "10.0.0.1:7200".to_string());
            cache.insert("device2".to_string(), "10.0.0.2:7200".to_string());
        }
        assert_eq!(state.device_cache.lock().await.len(), 2);

        // Clear
        state.device_cache.lock().await.clear();
        assert_eq!(state.device_cache.lock().await.len(), 0);
    }
}
