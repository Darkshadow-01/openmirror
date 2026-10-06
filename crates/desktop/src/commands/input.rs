// Input handling commands: touch, key, scroll, rotate, screenshot.
// All input now goes through the encrypted control channel.
// Control is blocked until the user verifies the SAS fingerprint.

use openmirror_core::protocol::control::{
    ControlEvent, KeyAction, KeyEvent, RotateEvent, ScrollEvent, TouchAction, TouchEvent,
};
use serde::Deserialize;
use specta::Type;
use tauri::State;

use crate::controls::input::{map_keycode, map_touch_coords};
use crate::render::Renderer;

use super::SessionState;

/// Check that SAS fingerprint has been verified. Blocks control until verified.
async fn require_sas_verified(state: &SessionState) -> Result<(), String> {
    if !*state.sas_verified.lock().await {
        return Err("SAS fingerprint not verified — verify the fingerprint before sending input".into());
    }
    Ok(())
}

/// Touch input payload for `send_touch`.
/// `x`/`y` are canvas-relative CSS px; `width`/`height` are the canvas CSS size
/// (not the DPR-scaled backing store); `frame_w`/`frame_h` are the device frame.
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
    require_sas_verified(&state).await?;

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
    );

    let key = (serial.clone(), input.pointer_id);
    let mut starts = state.touch_starts.lock().await;

    match action {
        TouchAction::Down => {
            starts.insert(key, (dev_x, dev_y));
            // Send Down event so Android knows a pointer landed
            let sender = state.control_sender.lock().await;
            let sender = sender.as_ref().ok_or("no active session")?;
            sender
                .send_control_event(&ControlEvent::Touch(TouchEvent {
                    pointer_id: input.pointer_id,
                    action: TouchAction::Down,
                    x: dev_x,
                    y: dev_y,
                    pressure: 1.0,
                    timestamp_us: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_micros() as u64,
                }))
                .await
        }
        TouchAction::Up => {
            if let Some((start_x, start_y)) = starts.remove(&key) {
                let dx = (dev_x - start_x).abs();
                let dy = (dev_y - start_y).abs();
                let sender = state.control_sender.lock().await;
                let sender = sender.as_ref().ok_or("no active session")?;
                if dx < 10.0 && dy < 10.0 {
                    // Small movement → tap: send Up at tap position
                    sender
                        .send_control_event(&ControlEvent::Touch(TouchEvent {
                            pointer_id: input.pointer_id,
                            action: TouchAction::Up,
                            x: dev_x,
                            y: dev_y,
                            pressure: 0.0,
                            timestamp_us: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap()
                                .as_micros() as u64,
                        }))
                        .await
                } else {
                    // Significant movement → swipe: send Move to end, then Up
                    sender
                        .send_control_event(&ControlEvent::Touch(TouchEvent {
                            pointer_id: input.pointer_id,
                            action: TouchAction::Move,
                            x: dev_x,
                            y: dev_y,
                            pressure: 1.0,
                            timestamp_us: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap()
                                .as_micros() as u64,
                        }))
                        .await?;
                    sender
                        .send_control_event(&ControlEvent::Touch(TouchEvent {
                            pointer_id: input.pointer_id,
                            action: TouchAction::Up,
                            x: dev_x,
                            y: dev_y,
                            pressure: 0.0,
                            timestamp_us: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap()
                                .as_micros() as u64,
                        }))
                        .await
                }
            } else {
                Ok(())
            }
        }
        TouchAction::Move => {
            let sender = state.control_sender.lock().await;
            let sender = sender.as_ref().ok_or("no active session")?;
            sender
                .send_control_event(&ControlEvent::Touch(TouchEvent {
                    pointer_id: input.pointer_id,
                    action: TouchAction::Move,
                    x: dev_x,
                    y: dev_y,
                    pressure: 1.0,
                    timestamp_us: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_micros() as u64,
                }))
                .await
        }
        TouchAction::Cancel => {
            starts.remove(&key);
            Ok(())
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn send_key(
    _serial: String,
    code: String,
    action: String,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    require_sas_verified(&state).await?;

    let keycode = map_keycode(&code).ok_or_else(|| format!("unmapped key: {code}"))?;

    let key_action = match action.as_str() {
        "down" => KeyAction::Down,
        "up" => KeyAction::Up,
        _ => return Err("invalid key action".into()),
    };

    let sender = state.control_sender.lock().await;
    let sender = sender.as_ref().ok_or("no active session")?;
    sender
        .send_control_event(&ControlEvent::Key(KeyEvent {
            keycode,
            action: key_action,
            character: None,
            modifiers: 0,
            timestamp_us: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_micros() as u64,
        }))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn send_scroll(
    _serial: String,
    hscroll: f32,
    vscroll: f32,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    require_sas_verified(&state).await?;

    let sender = state.control_sender.lock().await;
    let sender = sender.as_ref().ok_or("no active session")?;
    sender
        .send_control_event(&ControlEvent::Scroll(ScrollEvent {
            hscroll,
            vscroll,
            timestamp_us: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_micros() as u64,
        }))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn send_rotate(
    _serial: String,
    rotation: i32,
    state: State<'_, SessionState>,
) -> Result<(), String> {
    require_sas_verified(&state).await?;

    let sender = state.control_sender.lock().await;
    let sender = sender.as_ref().ok_or("no active session")?;
    sender
        .send_control_event(&ControlEvent::Rotate(RotateEvent {
            rotation,
            timestamp_us: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_micros() as u64,
        }))
        .await
}

#[tauri::command]
#[specta::specta]
#[cfg(feature = "ffmpeg")]
pub async fn take_screenshot(
    _serial: String,
    renderer: State<'_, std::sync::Arc<Renderer>>,
) -> Result<Vec<u8>, String> {
    renderer.screenshot().await
}

#[tauri::command]
#[specta::specta]
#[cfg(not(feature = "ffmpeg"))]
pub async fn take_screenshot(
    _serial: String,
    _renderer: State<'_, std::sync::Arc<Renderer>>,
) -> Result<Vec<u8>, String> {
    Err("ffmpeg feature not enabled".into())
}
