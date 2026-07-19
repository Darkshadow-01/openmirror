// Input handling commands: touch, key, scroll, rotate, screenshot.

use openmirror_core::protocol::control::TouchAction;
use openmirror_core::transport::adb;
use serde::Deserialize;
use specta::Type;
use tauri::State;

use crate::controls::input::{map_keycode, map_touch_coords};
use crate::render::{Renderer, ScaleMode};

use super::SessionState;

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
    renderer: State<'_, std::sync::Arc<Renderer>>,
) -> Result<Vec<u8>, String> {
    renderer.screenshot().await
}
