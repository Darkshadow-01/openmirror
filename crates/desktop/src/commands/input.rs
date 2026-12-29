// Input handling commands: touch, key, scroll, rotate, screenshot.
// Input travels over the active encrypted LAN control channel when a LAN
// session owns the leg, otherwise over the USB encrypted control channel.
// Control is blocked until the user verifies the SAS fingerprint.

use std::sync::Arc;

use openmirror_core::protocol::control::{
    validate_multi_touch_event, ControlEvent, DeviceControlAction, DeviceControlEvent, InputMode,
    InputModeEvent, KeyAction, KeyEvent, MultiTouchEvent, RelativeMouseEvent, RotateEvent,
    ScrollEvent, TextEvent, TouchAction, TouchEvent, TouchPointer, MULTI_TOUCH_MAX_POINTERS,
    MULTI_TOUCH_MAX_POINTER_ID, TEXT_INPUT_MAX_BYTES,
};
use serde::Deserialize;
use specta::Type;
use tauri::State;

use crate::controls::input::{is_valid_modifier_state, map_keycode, map_touch_coords};
use crate::render::Renderer;

use super::continuity::ContinuityState;
use super::SessionState;

/// Check that SAS fingerprint has been verified. Blocks control until verified.
async fn require_sas_verified(state: &SessionState) -> Result<(), String> {
    if !*state.sas_verified.lock().await {
        return Err(
            "SAS fingerprint not verified — verify the fingerprint before sending input".into(),
        );
    }
    Ok(())
}

/// Route a control event sequence to the active LAN leg when one exists; an
/// installed LAN session owns the event even when send fails (no silent USB
/// fallback). USB remains the transport for USB-only sessions.
async fn send_control_events(
    state: &SessionState,
    continuity: &ContinuityState,
    events: &[ControlEvent],
) -> Result<(), String> {
    if events.is_empty() {
        return Ok(());
    }
    if continuity.send_control(events).await? {
        return Ok(());
    }
    if !continuity.usb_allows(openmirror_core::protocol::continuity::CAPABILITY_CONTROL) {
        return Err("control is disabled for this device".into());
    }
    let sender = state.control_sender.lock().await;
    let sender = sender.as_ref().ok_or("no active session")?;
    for event in events {
        sender.send_control_event(event).await?;
    }
    Ok(())
}

fn touch_event(
    pointer_id: i32,
    action: TouchAction,
    x: f32,
    y: f32,
    pressure: f32,
) -> ControlEvent {
    ControlEvent::Touch(TouchEvent {
        pointer_id,
        action,
        x,
        y,
        pressure,
        timestamp_us: now_us(),
    })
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

/// Shared command body: map canvas coordinates once, apply tap-vs-swipe
/// touch semantics, and send over the active encrypted control transport.
pub(crate) async fn send_touch_command(
    serial: String,
    input: TouchInput,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    if input.pointer_id < 0 {
        return Err("invalid pointer id".into());
    }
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

    let key = (serial, input.pointer_id);
    let mut starts = state.touch_starts.lock().await;

    match action {
        TouchAction::Down => {
            starts.insert(key, (dev_x, dev_y));
            drop(starts);
            send_control_events(
                state,
                continuity,
                &[touch_event(
                    input.pointer_id,
                    TouchAction::Down,
                    dev_x,
                    dev_y,
                    1.0,
                )],
            )
            .await
        }
        TouchAction::Up => {
            let Some((start_x, start_y)) = starts.remove(&key) else {
                return Ok(());
            };
            drop(starts);
            let dx = (dev_x - start_x).abs();
            let dy = (dev_y - start_y).abs();
            if dx < 10.0 && dy < 10.0 {
                send_control_events(
                    state,
                    continuity,
                    &[touch_event(
                        input.pointer_id,
                        TouchAction::Up,
                        dev_x,
                        dev_y,
                        0.0,
                    )],
                )
                .await
            } else {
                send_control_events(
                    state,
                    continuity,
                    &[
                        touch_event(input.pointer_id, TouchAction::Move, dev_x, dev_y, 1.0),
                        touch_event(input.pointer_id, TouchAction::Up, dev_x, dev_y, 0.0),
                    ],
                )
                .await
            }
        }
        TouchAction::Move => {
            drop(starts);
            send_control_events(
                state,
                continuity,
                &[touch_event(
                    input.pointer_id,
                    TouchAction::Move,
                    dev_x,
                    dev_y,
                    1.0,
                )],
            )
            .await
        }
        TouchAction::Cancel => {
            starts.remove(&key);
            drop(starts);
            send_control_events(
                state,
                continuity,
                &[touch_event(
                    input.pointer_id,
                    TouchAction::Cancel,
                    dev_x,
                    dev_y,
                    0.0,
                )],
            )
            .await
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn send_touch(
    serial: String,
    input: TouchInput,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_touch_command(serial, input, state.inner(), continuity.inner()).await
}

/// Multi-touch pointer sample payload for `send_multi_touch`; coordinates use
/// the same canvas-relative CSS px contract as `TouchInput`.
#[derive(Deserialize, Type)]
pub struct MultiTouchPointerInput {
    pub action: String,
    pub x: f32,
    pub y: f32,
    pub pointer_id: i32,
}

/// Multi-touch gesture payload for `send_multi_touch`.
#[derive(Deserialize, Type)]
pub struct MultiTouchInput {
    pub pointers: Vec<MultiTouchPointerInput>,
    pub width: u32,
    pub height: u32,
    pub frame_w: u32,
    pub frame_h: u32,
}

fn parse_touch_action(action: &str) -> Result<TouchAction, String> {
    match action {
        "down" => Ok(TouchAction::Down),
        "up" => Ok(TouchAction::Up),
        "move" => Ok(TouchAction::Move),
        "cancel" => Ok(TouchAction::Cancel),
        _ => Err("invalid touch action".into()),
    }
}

/// Shared command body: validate all pointer samples fail-closed, map every
/// pointer through the single-source canvas→frame mapping, and send one
/// MultiTouch event over the active encrypted control transport. Cancel
/// removes every active pointer for the serial so a lost browser touch can
/// never leave a phantom finger down on the device.
pub(crate) async fn send_multi_touch_command(
    serial: String,
    input: MultiTouchInput,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    if input.pointers.is_empty() || input.pointers.len() > MULTI_TOUCH_MAX_POINTERS {
        return Err("multi-touch pointer count out of bounds".into());
    }

    let mut pointers = Vec::with_capacity(input.pointers.len());
    for pointer in &input.pointers {
        let action = parse_touch_action(&pointer.action)?;
        if !(0..=MULTI_TOUCH_MAX_POINTER_ID).contains(&pointer.pointer_id) {
            return Err("invalid pointer id".into());
        }
        let (x, y) = map_touch_coords(
            pointer.x,
            pointer.y,
            input.width,
            input.height,
            input.frame_w,
            input.frame_h,
        );
        let pressure = match action {
            TouchAction::Down | TouchAction::Move => 1.0,
            TouchAction::Up | TouchAction::Cancel => 0.0,
        };
        pointers.push(TouchPointer {
            pointer_id: pointer.pointer_id,
            action,
            x,
            y,
            pressure,
        });
    }

    let is_cancel = pointers
        .iter()
        .any(|pointer| pointer.action == TouchAction::Cancel);
    let mut active = state.multi_touch_pointers.lock().await;
    if is_cancel {
        let cancelled: Vec<TouchPointer> = active
            .iter()
            .filter(|((s, _), _)| s == &serial)
            .map(|((_, id), &(x, y))| TouchPointer {
                pointer_id: *id,
                action: TouchAction::Cancel,
                x,
                y,
                pressure: 0.0,
            })
            .collect();
        if !cancelled.is_empty() {
            pointers = cancelled;
        }
    }
    let event = MultiTouchEvent {
        pointers,
        timestamp_us: now_us(),
    };
    // Validate the final frame before touching tracking state so a rejected
    // batch can never desynchronize cancel tracking from the device.
    validate_multi_touch_event(&event).map_err(|e| e.to_string())?;
    if is_cancel {
        active.retain(|(s, _), _| s != &serial);
    } else {
        for pointer in &event.pointers {
            let key = (serial.clone(), pointer.pointer_id);
            match pointer.action {
                TouchAction::Down | TouchAction::Move => {
                    active.insert(key, (pointer.x, pointer.y));
                }
                TouchAction::Up => {
                    active.remove(&key);
                }
                TouchAction::Cancel => {}
            }
        }
    }
    drop(active);

    send_control_events(state, continuity, &[ControlEvent::MultiTouch(event)]).await
}

#[tauri::command]
#[specta::specta]
pub async fn send_multi_touch(
    serial: String,
    input: MultiTouchInput,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_multi_touch_command(serial, input, state.inner(), continuity.inner()).await
}

fn now_us() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

/// Parse an optional key character from the IPC boundary: exactly one Unicode
/// scalar value or absent. Multi-codepoint/empty strings fail closed.
fn parse_key_character(character: Option<String>) -> Result<Option<char>, String> {
    match character {
        None => Ok(None),
        Some(value) => {
            let mut chars = value.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Ok(Some(c)),
                _ => Err("key character must be exactly one Unicode character".into()),
            }
        }
    }
}

/// Shared command body: map a browser key code once and send the Android key.
#[cfg(test)]
pub(crate) async fn send_key_command(
    code: String,
    action: String,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    send_key_with_meta_command(code, action, 0, None, state, continuity).await
}

/// Shared key path carrying modifier/meta state and an optional Unicode
/// character. Keys with no Android keycode but a single printable character
/// fall back to `ControlEvent::Text` on Down (Up is a paired no-op, matching
/// the Android injector's character Down/Up behavior).
pub(crate) async fn send_key_with_meta_command(
    code: String,
    action: String,
    modifiers: u32,
    character: Option<String>,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    if !is_valid_modifier_state(modifiers) {
        return Err("invalid key modifiers".into());
    }
    let key_action = match action.as_str() {
        "down" => KeyAction::Down,
        "up" => KeyAction::Up,
        _ => return Err("invalid key action".into()),
    };
    let character = parse_key_character(character)?;

    let Some(keycode) = map_keycode(&code) else {
        return match (key_action, character) {
            (KeyAction::Down, Some(c)) => {
                send_control_events(
                    state,
                    continuity,
                    &[ControlEvent::Text(TextEvent {
                        text: c.to_string(),
                    })],
                )
                .await
            }
            // The Down already injected text (or nothing was sent); never emit
            // a raw unmatched keycode for the Up.
            (KeyAction::Up, Some(_)) => Ok(()),
            _ => Err(format!("unmapped key: {code}")),
        };
    };

    send_control_events(
        state,
        continuity,
        &[ControlEvent::Key(KeyEvent {
            keycode,
            action: key_action,
            character,
            modifiers,
            timestamp_us: now_us(),
        })],
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn send_key(
    _serial: String,
    code: String,
    action: String,
    modifiers: Option<u32>,
    character: Option<String>,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_key_with_meta_command(
        code,
        action,
        modifiers.unwrap_or(0),
        character,
        state.inner(),
        continuity.inner(),
    )
    .await
}

/// Shared command body: send bounded UTF-8 text over the encrypted control
/// channel (IME/composition commits and non-ASCII text-commit fallback).
pub(crate) async fn send_text_command(
    text: String,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    if text.is_empty() {
        return Err("text must not be empty".into());
    }
    if text.len() > TEXT_INPUT_MAX_BYTES {
        return Err(format!(
            "text input exceeds {TEXT_INPUT_MAX_BYTES} UTF-8 bytes"
        ));
    }

    send_control_events(state, continuity, &[ControlEvent::Text(TextEvent { text })]).await
}

#[tauri::command]
#[specta::specta]
pub async fn send_text(
    _serial: String,
    text: String,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_text_command(text, state.inner(), continuity.inner()).await
}

/// Whitelist for the raw-keycode path behind the Home/Back/Recents cluster.
fn is_valid_raw_keycode(keycode: u32) -> bool {
    matches!(keycode, 3 | 4 | 187)
}

/// Shared command body: validate the raw keycode allowlist and send it.
pub(crate) async fn send_keycode_command(
    keycode: u32,
    action: String,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    if !is_valid_raw_keycode(keycode) {
        return Err(format!("invalid keycode: {keycode}"));
    }

    let key_action = match action.as_str() {
        "down" => KeyAction::Down,
        "up" => KeyAction::Up,
        _ => return Err("invalid key action".into()),
    };

    send_control_events(
        state,
        continuity,
        &[ControlEvent::Key(KeyEvent {
            keycode,
            action: key_action,
            character: None,
            modifiers: 0,
            timestamp_us: now_us(),
        })],
    )
    .await
}

/// Inject a raw Android keycode over the encrypted control channel.
#[tauri::command]
#[specta::specta]
pub async fn send_keycode(
    _serial: String,
    keycode: u32,
    action: String,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_keycode_command(keycode, action, state.inner(), continuity.inner()).await
}

/// Shared command body: reject non-finite scroll values and send the scroll.
pub(crate) async fn send_scroll_command(
    hscroll: f32,
    vscroll: f32,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    if !hscroll.is_finite() || !vscroll.is_finite() {
        return Err("scroll values must be finite".into());
    }

    send_control_events(
        state,
        continuity,
        &[ControlEvent::Scroll(ScrollEvent {
            hscroll,
            vscroll,
            timestamp_us: now_us(),
        })],
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn send_scroll(
    _serial: String,
    hscroll: f32,
    vscroll: f32,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_scroll_command(hscroll, vscroll, state.inner(), continuity.inner()).await
}

/// Shared command body: parse a kind-only device control action and send it
/// over the active encrypted control transport. No action content is logged.
pub(crate) async fn send_device_control_command(
    action: String,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    let action = DeviceControlAction::parse(&action)
        .ok_or_else(|| format!("invalid device control action: {action}"))?;

    send_control_events(
        state,
        continuity,
        &[ControlEvent::DeviceControl(DeviceControlEvent {
            action,
            timestamp_us: now_us(),
        })],
    )
    .await
}

/// Trusted device controls: screen off, stay awake, power, and volume keys.
#[tauri::command]
#[specta::specta]
pub async fn send_device_control(
    _serial: String,
    action: String,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_device_control_command(action, state.inner(), continuity.inner()).await
}

/// Shared command body: validate the absolute quarter-turn rotation and
/// route Rotate over the active encrypted control transport (LAN or USB).
pub(crate) async fn send_rotate_command(
    rotation: i32,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    if !(0..=3).contains(&rotation) {
        return Err("rotation must be 0..=3".into());
    }
    send_control_events(
        state,
        continuity,
        &[ControlEvent::Rotate(RotateEvent {
            rotation,
            timestamp_us: now_us(),
        })],
    )
    .await
}

/// Select injected input (default) or the helper's physical UHID mode.
pub(crate) async fn send_input_mode_command(
    mode: String,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    let mode = InputMode::parse(&mode).ok_or_else(|| format!("invalid input mode: {mode}"))?;

    send_control_events(
        state,
        continuity,
        &[ControlEvent::InputMode(InputModeEvent {
            mode,
            timestamp_us: now_us(),
        })],
    )
    .await
}

/// Toggle physical HID keyboard/mouse mode on the shell helper.
#[tauri::command]
#[specta::specta]
pub async fn send_input_mode(
    _serial: String,
    mode: String,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_input_mode_command(mode, state.inner(), continuity.inner()).await
}

/// Validate relative mouse deltas/buttons against the HID wire bounds.
fn validate_relative_mouse(dx: i32, dy: i32, buttons: i32) -> Result<(i16, i16, u8), String> {
    let dx = i16::try_from(dx).map_err(|_| "relative mouse dx out of range".to_string())?;
    let dy = i16::try_from(dy).map_err(|_| "relative mouse dy out of range".to_string())?;
    let buttons =
        u8::try_from(buttons).map_err(|_| "relative mouse buttons out of range".to_string())?;
    Ok((dx, dy, buttons))
}

/// Shared command body: send bounded relative mouse movement/buttons.
pub(crate) async fn send_relative_mouse_command(
    dx: i32,
    dy: i32,
    buttons: i32,
    state: &SessionState,
    continuity: &ContinuityState,
) -> Result<(), String> {
    require_sas_verified(state).await?;

    let (dx, dy, buttons) = validate_relative_mouse(dx, dy, buttons)?;

    send_control_events(
        state,
        continuity,
        &[ControlEvent::RelativeMouse(RelativeMouseEvent {
            dx,
            dy,
            buttons,
            timestamp_us: now_us(),
        })],
    )
    .await
}

/// Relative mouse movement/buttons for the UHID mouse device.
#[tauri::command]
#[specta::specta]
pub async fn send_relative_mouse(
    _serial: String,
    dx: i32,
    dy: i32,
    buttons: i32,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_relative_mouse_command(dx, dy, buttons, state.inner(), continuity.inner()).await
}

#[tauri::command]
#[specta::specta]
pub async fn send_rotate(
    _serial: String,
    rotation: i32,
    state: State<'_, SessionState>,
    continuity: State<'_, Arc<ContinuityState>>,
) -> Result<(), String> {
    send_rotate_command(rotation, state.inner(), continuity.inner()).await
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

#[cfg(test)]
mod tests {
    use super::{
        is_valid_raw_keycode, parse_key_character, require_sas_verified,
        send_device_control_command, send_input_mode_command, send_relative_mouse_command,
        SessionState,
    };
    use crate::commands::continuity::ContinuityState;

    #[test]
    fn test_raw_keycode_whitelist() {
        assert!(is_valid_raw_keycode(3));
        assert!(is_valid_raw_keycode(4));
        assert!(is_valid_raw_keycode(187));
        assert!(!is_valid_raw_keycode(0));
        assert!(!is_valid_raw_keycode(5));
        assert!(!is_valid_raw_keycode(24));
        assert!(!is_valid_raw_keycode(26));
        assert!(!is_valid_raw_keycode(122));
        assert!(!is_valid_raw_keycode(u32::MAX));
    }

    #[tokio::test]
    async fn sas_gate_blocks_unverified_input() {
        let state = SessionState::new();
        assert!(require_sas_verified(&state).await.is_err());
        *state.sas_verified.lock().await = true;
        assert!(require_sas_verified(&state).await.is_ok());
    }

    #[test]
    fn key_character_must_be_one_unicode_scalar() {
        assert_eq!(parse_key_character(None).unwrap(), None);
        assert_eq!(parse_key_character(Some("a".into())).unwrap(), Some('a'));
        assert_eq!(parse_key_character(Some("é".into())).unwrap(), Some('é'));
        assert_eq!(parse_key_character(Some("🚀".into())).unwrap(), Some('🚀'));
        assert!(parse_key_character(Some(String::new())).is_err());
        assert!(parse_key_character(Some("ab".into())).is_err());
    }

    #[tokio::test]
    async fn input_mode_and_relative_mouse_validate_and_require_sas() {
        let continuity = ContinuityState::new();
        let state = SessionState::new();
        assert!(send_input_mode_command("uhid".into(), &state, &continuity)
            .await
            .is_err());
        assert!(send_relative_mouse_command(1, 2, 1, &state, &continuity)
            .await
            .is_err());

        *state.sas_verified.lock().await = true;
        assert!(send_input_mode_command("bogus".into(), &state, &continuity)
            .await
            .is_err());
        assert!(
            send_relative_mouse_command(32768, 0, 0, &state, &continuity)
                .await
                .is_err()
        );
        assert!(
            send_relative_mouse_command(0, -32769, 0, &state, &continuity)
                .await
                .is_err()
        );
        assert!(send_relative_mouse_command(0, 0, 256, &state, &continuity)
            .await
            .is_err());
        assert!(send_relative_mouse_command(0, 0, -1, &state, &continuity)
            .await
            .is_err());
        // Valid input reaches the transport layer, which fails here without a session.
        assert!(send_input_mode_command("uhid".into(), &state, &continuity)
            .await
            .is_err());
        assert!(
            send_relative_mouse_command(-32768, 32767, 255, &state, &continuity)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn device_control_rejects_unverified_unknown_action_and_missing_session() {
        let continuity = ContinuityState::new();
        let state = SessionState::new();
        assert!(
            send_device_control_command("screen_off".into(), &state, &continuity)
                .await
                .is_err()
        );

        *state.sas_verified.lock().await = true;
        assert!(
            send_device_control_command("volume_up".into(), &state, &continuity)
                .await
                .is_err()
        );
        assert!(
            send_device_control_command("bogus".into(), &state, &continuity)
                .await
                .is_err()
        );
    }
}
