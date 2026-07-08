use std::collections::HashMap;
use std::sync::Arc;

use openmirror_core::protocol::control::{
    ControlEvent, KeyAction, KeyEvent, ScrollEvent, TouchAction, TouchEvent,
};
use openmirror_core::protocol::frame::FramePayload;
use openmirror_core::transport::adb;
use openmirror_core::transport::raw_video::RawVideoStream;
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::sync::Mutex;
use tauri::State;

use crate::controls::input::{map_keycode, map_touch_coords};
use crate::render::{Renderer, ScaleMode};

use openmirror_core::control::SessionController;

pub struct SessionState {
    pub sessions: Mutex<HashMap<String, Arc<SessionController>>>,
}

impl SessionState {
    pub fn new() -> Self {
        Self { sessions: Mutex::new(HashMap::new()) }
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
    let mut sessions = state.sessions.lock().await;
    sessions.remove(&serial);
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
    let sessions = state.sessions.lock().await;
    let controller = sessions.get(&serial).ok_or("session not found")?;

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

    let event = ControlEvent::Touch(TouchEvent {
        pointer_id: input.pointer_id,
        action,
        x: dev_x,
        y: dev_y,
        pressure: 1.0,
        timestamp_us: 0,
    });

    controller.send_control(event).await
}

#[tauri::command]
#[specta::specta]
pub async fn send_key(
    serial: String,
    code: String,
    action: String,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    let sessions = state.sessions.lock().await;
    let controller = sessions.get(&serial).ok_or("session not found")?;

    let key_action = match action.as_str() {
        "down" => KeyAction::Down,
        "up" => KeyAction::Up,
        _ => return Err("invalid key action".into()),
    };

    let keycode = map_keycode(&code).ok_or_else(|| format!("unmapped key: {code}"))?;

    let event = ControlEvent::Key(KeyEvent {
        keycode,
        action: key_action,
        character: None,
        modifiers: 0,
        timestamp_us: 0,
    });

    controller.send_control(event).await
}

#[tauri::command]
#[specta::specta]
pub async fn send_scroll(
    serial: String,
    hscroll: f32,
    vscroll: f32,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    let sessions = state.sessions.lock().await;
    let controller = sessions.get(&serial).ok_or("session not found")?;

    let event = ControlEvent::Scroll(ScrollEvent {
        hscroll,
        vscroll,
        timestamp_us: 0,
    });

    controller.send_control(event).await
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


/// Unencrypted raw video session for testing the APK (Phase 2 + 3 integration).
/// Reads H.264 frames directly from the ADB-forwarded port (no handshake, no encryption).
/// Probes the connection first — the ADB TCP forward can succeed even when the
/// Android socket isn't ready (user hasn't granted permission yet). Only returns
/// `Ok` after receiving the first frame, so the frontend retry loop works correctly.
#[tauri::command]
#[specta::specta]
pub async fn start_raw_session(
    _serial: String,
    port: u16,
    _state: State<'_, SessionState>,
    renderer: State<'_, Arc<Renderer>>,
) -> Result<(), String> {
    use std::time::Duration;
    use tokio::time::timeout;

    tracing::info!("[diag] start_raw_session called, port={port}");
    // Retry loop: connect and probe until we get a valid frame or timeout out
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let mut attempt = 0;
    let mut r: Arc<Renderer>;
    loop {
        attempt += 1;
        tracing::info!("[diag] attempt {attempt}: trying to connect to port {port}");
        let mut stream = match RawVideoStream::connect(port).await {
            Ok(s) => {
                tracing::info!("[diag] attempt {attempt}: TCP connection established");
                s
            }
            Err(e) => {
                tracing::warn!("[diag] attempt {attempt}: TCP connect failed: {e}");
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!("timed out waiting for video stream (60s), last error: {e}"));
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        };
        r = renderer.inner().clone();

        tracing::info!("[diag] attempt {attempt}: waiting for first frame (5s timeout)");
        match timeout(Duration::from_secs(5), stream.read_frame()).await {
            Ok(Ok(frame)) => {
                let capture_us = frame.timestamp_us;
                tracing::info!("[diag] attempt {attempt}: first frame received, seq={} ts={}", frame.seq, capture_us);
                if let FramePayload::Video(vf) = frame.payload {
                    r.feed_nal(&vf.data.data, vf.width, vf.height, vf.timestamp_us)
                        .map_err(|e| format!("feed_nal: {e}"))?;
                }
                // Stream consumed the first frame; spawn reader with remaining data
                tauri::async_runtime::spawn(async move {
                    tracing::info!("[diag] reader task started");
                    loop {
                        let arrival = std::time::Instant::now();
                        match stream.read_frame().await {
                            Ok(frame) => {
                                let capture_us = frame.timestamp_us;
                                let arrival_us = arrival.elapsed().as_micros() as u64;
                                let capture_to_arrival_ms = arrival_us.saturating_sub(capture_us) / 1000;
                                tracing::trace!("[diag] frame seq={} ts={} capture_to_arrival={}ms", frame.seq, frame.timestamp_us, capture_to_arrival_ms);
                                if let FramePayload::Video(vf) = frame.payload {
                                    if let Err(e) = r.feed_nal(
                                        &vf.data.data, vf.width, vf.height, vf.timestamp_us,
                                    ) {
                                        tracing::error!("[diag] feed_nal error: {e}");
                                    }
                                }
                            }
                            Err(e) => {
                                tracing::error!("[diag] raw video read error: {e}");
                                break;
                            }
                        }
                    }
                    tracing::warn!("[diag] reader task ended");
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
            return Err("timed out waiting for video stream (60s)".into());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}
