// Input handling commands: touch, key, scroll, rotate, clipboard, screenshot.
// All input now goes through the encrypted control channel.
// Control is blocked until the user verifies the SAS fingerprint.

use openmirror_core::protocol::control::{
    ClipboardEvent, ControlEvent, KeyAction, KeyEvent, RotateEvent, ScrollEvent, TouchAction,
    TouchEvent, CLIPBOARD_TEXT_MAX_BYTES,
};
use serde::Deserialize;
use specta::Type;
use tauri::State;

use std::sync::Arc;

use crate::controls::input::{map_keycode, map_touch_coords};
use crate::render::Renderer;

use super::{DatabaseState, SessionState};

/// Check that SAS fingerprint has been verified. Blocks control until verified.
async fn require_sas_verified(state: &SessionState) -> Result<(), String> {
    if !*state.sas_verified.lock().await {
        return Err(
            "SAS fingerprint not verified — verify the fingerprint before sending input".into(),
        );
    }
    Ok(())
}

/// Record an audited control event when the opt-in is on (scorecard:
/// `control_events` with default-off opt-in). Never fails the input path —
/// the cached `DatabaseState` flag is O(1), and the INSERT runs on a
/// detached task so an autocommit commit can't add latency to touch
/// streaming (code-reviewer 🟡: the write, not the check, is the cost).
/// A logging error (session already pruned, db closed) is logged and dropped.
async fn record_control_event_if_enabled(
    database_state: &State<'_, Arc<DatabaseState>>,
    state: &SessionState,
    kind: &'static str,
) {
    if !database_state
        .control_events_enabled
        .load(std::sync::atomic::Ordering::Relaxed)
    {
        return;
    }
    let Some(session_id) = state.current_session_id.lock().await.clone() else {
        return;
    };
    let db_state = database_state.inner().clone();
    tauri::async_runtime::spawn(async move {
        let db_guard = db_state.db.lock().await;
        if let Some(db) = db_guard.as_ref() {
            if let Err(e) = db.record_control_event(&session_id, kind) {
                tracing::debug!("[audit] control_events insert failed: {e}");
            }
        }
    });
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
    database_state: State<'_, Arc<DatabaseState>>,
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

    // Audit honesty (code-reviewer 🟡7 + privacy reviewer 🟡5): record only
    // what actually left this computer — Cancel and an Up with no recorded
    // start write nothing to the wire — and only kinds with audit signal:
    // a pointer Move would add hundreds of coordinate-less rows per drag
    // (the stored row has no x/y anyway; down/up per gesture is the audit).
    let audit_kind: Option<&'static str> = match &action {
        TouchAction::Down => Some("touch"),
        TouchAction::Up if starts.contains_key(&key) => Some("touch"),
        TouchAction::Move | TouchAction::Cancel | TouchAction::Up => None,
    };

    let result = match action {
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
    };
    if result.is_ok() {
        if let Some(kind) = audit_kind {
            record_control_event_if_enabled(&database_state, &state, kind).await;
        }
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn send_key(
    _serial: String,
    code: String,
    action: String,
    state: State<'_, SessionState>,
    database_state: State<'_, Arc<DatabaseState>>,
) -> Result<(), String> {
    require_sas_verified(&state).await?;

    let keycode = map_keycode(&code).ok_or_else(|| format!("unmapped key: {code}"))?;

    let key_action = match action.as_str() {
        "down" => KeyAction::Down,
        "up" => KeyAction::Up,
        _ => return Err("invalid key action".into()),
    };

    let result = {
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
    };
    if result.is_ok() {
        record_control_event_if_enabled(&database_state, &state, "key").await;
    }
    result
}

/// U2 (nav parity): whitelist for the raw-keycode path behind the
/// Home/Back/Recents cluster. `send_key` maps DOM codes through
/// `map_keycode`, whose `"Home"` entry is Android `KEYCODE_MOVE_HOME`
/// (122 — cursor to line start); system navigation needs `KEYCODE_HOME`
/// (3), `KEYCODE_BACK` (4) and `KEYCODE_APP_SWITCH` (187), none of which
/// a DOM code can express.
///
/// Exact-match, not a range: the device injects unfiltered
/// (`InputInjector` → `InputManager`), so the desktop is the ONLY
/// boundary — a wide range would reopen codes no DOM key can reach
/// (POWER=26, CALL=5, VOLUME, MEDIA…). U2 has exactly three callers;
/// widening is a deliberate one-line PR when a caller lands.
fn is_valid_raw_keycode(keycode: u32) -> bool {
    matches!(keycode, 3 | 4 | 187)
}

/// U2: inject a raw Android keycode over the encrypted control channel.
/// Same wire event, same SAS/session guards and same audit row as
/// `send_key` — only the desktop-side DOM table is skipped. Every event
/// is recorded as a `key` control event under the existing default-off
/// opt-in.
#[tauri::command]
#[specta::specta]
pub async fn send_keycode(
    _serial: String,
    keycode: u32,
    action: String,
    state: State<'_, SessionState>,
    database_state: State<'_, Arc<DatabaseState>>,
) -> Result<(), String> {
    require_sas_verified(&state).await?;

    if !is_valid_raw_keycode(keycode) {
        return Err(format!("invalid keycode: {keycode}"));
    }

    let key_action = match action.as_str() {
        "down" => KeyAction::Down,
        "up" => KeyAction::Up,
        _ => return Err("invalid key action".into()),
    };

    let result = {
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
    };
    if result.is_ok() {
        record_control_event_if_enabled(&database_state, &state, "key").await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{
        ensure_active_serial, is_valid_raw_keycode, require_sas_verified, validate_clipboard_text,
        SessionState,
    };

    #[test]
    fn test_raw_keycode_whitelist() {
        // The U2 nav cluster's keycodes: HOME=3, BACK=4, APP_SWITCH=187.
        assert!(is_valid_raw_keycode(3));
        assert!(is_valid_raw_keycode(4));
        assert!(is_valid_raw_keycode(187));
        // Everything else is rejected — including the hardware-ish codes
        // no DOM key maps to (raw u32 would otherwise reach them) and
        // garbage.
        assert!(!is_valid_raw_keycode(0));
        assert!(!is_valid_raw_keycode(5)); // CALL
        assert!(!is_valid_raw_keycode(24)); // VOLUME_UP
        assert!(!is_valid_raw_keycode(26)); // POWER
        assert!(!is_valid_raw_keycode(122)); // MOVE_HOME — text path only
        assert!(!is_valid_raw_keycode(u32::MAX));
    }

    /// C3 negative: the SAS gate every input command opens with (including
    /// `send_clipboard`) fails closed until the fingerprint is verified —
    /// pre-SAS nothing can be built for the wire, variant 5 included.
    #[tokio::test]
    async fn sas_gate_blocks_unverified_input() {
        let state = SessionState::new();
        assert!(require_sas_verified(&state).await.is_err());
        *state.sas_verified.lock().await = true;
        assert!(require_sas_verified(&state).await.is_ok());
    }

    /// C3 structural: `send_clipboard` must open with the SAS gate before it
    /// can build a `ControlEvent::Clipboard`, and must never hand the text to
    /// the audit path (only the fixed `"clipboard"` kind).
    #[test]
    fn send_clipboard_opens_with_sas_gate_and_never_audits_content() {
        let src = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/commands/input.rs"
        ))
        .expect("read input.rs");
        // rsplit: the literal also appears in this test's own source above the
        // real function — take the LAST occurrence (the actual command).
        let body = src
            .rsplit_once("pub async fn send_clipboard")
            .expect("send_clipboard exists")
            .1
            .split("#[tauri::command]")
            .next()
            .expect("command body");

        let gate = body
            .find("require_sas_verified(&state).await?")
            .expect("SAS gate");
        let wire = body
            .find("send_control_event(&ControlEvent::Clipboard")
            .expect("clipboard event sent");
        assert!(gate < wire, "SAS gate must run before the event is built");
        // F7 structural: the destination guard runs before the wire too —
        // a mismatched serial fails closed with no send and no audit row
        // (the audit call sits behind `result.is_ok()` below the send).
        let guard = body
            .find("ensure_active_serial(&state, &serial).await?")
            .expect("active-serial destination guard");
        assert!(
            guard < wire,
            "destination guard must run before the event is built"
        );
        assert!(
            body.contains(
                r#"record_control_event_if_enabled(&database_state, &state, "clipboard")"#
            ),
            "audit row must be the fixed kind — content is never recorded"
        );
        assert!(
            !body.contains("tracing::") && !body.contains("println!"),
            "clipboard text must never reach a log"
        );
        // F6: length-only diagnostics — no error string may interpolate the
        // clipboard content itself (only byte counts). Prefix match on
        // `{text` catches `{text:?}` / field access; `{}` catches positional
        // `format!("{}", text)` smuggling (round-2 💭A — both verified to
        // fire on those forms and stay green on the current source).
        assert!(
            !body.contains("{text") && !body.contains("{}"),
            "errors must be length-only"
        );
        // F6 also covers the F3 extract — the actual error strings now live
        // in `validate_clipboard_text`, so pin the contract there too.
        // rsplit: this test's own source mentions the helper name earlier;
        // take the LAST occurrence (the real definition).
        let validator = src
            .rsplit_once("fn validate_clipboard_text")
            .expect("validator exists")
            .1
            .split_once("async fn ensure_active_serial")
            .expect("validator ends before the next helper")
            .0;
        assert!(
            !validator.contains("{text") && !validator.contains("{}"),
            "validator errors must be length-only"
        );
    }

    /// C3 (F3): the extracted validator rejects empty text and enforces the
    /// byte cap with byte semantics (not chars) — at-cap is inclusive,
    /// cap+1 fails even when the char count is at the cap.
    #[test]
    fn validate_clipboard_text_enforces_empty_and_byte_cap() {
        use openmirror_core::protocol::control::CLIPBOARD_TEXT_MAX_BYTES;
        const CAP: usize = CLIPBOARD_TEXT_MAX_BYTES;

        assert!(
            validate_clipboard_text("").is_err(),
            "empty must be rejected"
        );

        let at_cap = "a".repeat(CAP);
        assert!(
            validate_clipboard_text(&at_cap).is_ok(),
            "at-cap ASCII must be accepted (cap is inclusive)"
        );

        let over_cap = "a".repeat(CAP + 1);
        let err = validate_clipboard_text(&over_cap).expect_err("cap+1 must be rejected");
        // Length-only contract: the error carries byte counts, never content.
        assert!(
            err.contains("262145"),
            "error reports the byte count: {err}"
        );
        assert!(!err.contains("aaaa"), "error must not carry content: {err}");

        // Byte semantics, not chars: CAP-1 ASCII + one 2-byte char = CAP+1
        // bytes (CAP chars) → rejected; one ASCII shorter → exactly CAP → ok.
        let mut multibyte_over = "a".repeat(CAP - 1);
        multibyte_over.push('é');
        assert_eq!(multibyte_over.len(), CAP + 1);
        assert!(
            validate_clipboard_text(&multibyte_over).is_err(),
            "cap is measured in bytes, not chars"
        );

        let mut multibyte_at = "a".repeat(CAP - 2);
        multibyte_at.push('é');
        assert_eq!(multibyte_at.len(), CAP);
        assert!(
            validate_clipboard_text(&multibyte_at).is_ok(),
            "exactly CAP bytes with a multibyte tail must pass"
        );
    }

    /// C3 (F7): the destination guard fails closed when the frontend's
    /// serial isn't the backend's active session — no send, no audit row —
    /// and passes when both share one source (USB `start_raw_session` /
    /// WiFi `connect_wifi` store the same string the frontend sends).
    #[tokio::test]
    async fn active_serial_mismatch_fails_closed() {
        let state = SessionState::new();
        // No live session → blocked.
        assert!(ensure_active_serial(&state, "serial-a").await.is_err());
        // Backend on B while the frontend still holds A → blocked.
        *state.active_serial.lock().await = Some("serial-b".into());
        assert!(ensure_active_serial(&state, "serial-a").await.is_err());
        // Same source → allowed.
        *state.active_serial.lock().await = Some("serial-a".into());
        assert!(ensure_active_serial(&state, "serial-a").await.is_ok());
    }
}

#[tauri::command]
#[specta::specta]
pub async fn send_scroll(
    _serial: String,
    hscroll: f32,
    vscroll: f32,
    state: State<'_, SessionState>,
    database_state: State<'_, Arc<DatabaseState>>,
) -> Result<(), String> {
    require_sas_verified(&state).await?;

    let result = {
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
    };
    if result.is_ok() {
        record_control_event_if_enabled(&database_state, &state, "scroll").await;
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn send_rotate(
    _serial: String,
    rotation: i32,
    state: State<'_, SessionState>,
    database_state: State<'_, Arc<DatabaseState>>,
) -> Result<(), String> {
    require_sas_verified(&state).await?;

    let result = {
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
    };
    if result.is_ok() {
        record_control_event_if_enabled(&database_state, &state, "rotate").await;
    }
    result
}

/// C3 (F3): fail-closed payload validation for the clipboard seed — empty
/// text and anything over the wire/device byte cap are rejected BEFORE the
/// event is built (same `CLIPBOARD_TEXT_MAX_BYTES` the device enforces
/// before its binder call). Length-only diagnostics: clipboard is
/// password/2FA-class data and must never reach logs, error strings or
/// audit rows.
fn validate_clipboard_text(text: &str) -> Result<(), String> {
    let byte_len = text.len();
    if byte_len == 0 {
        return Err("clipboard text is empty".into());
    }
    if byte_len > CLIPBOARD_TEXT_MAX_BYTES {
        return Err(format!(
            "clipboard text too large: {byte_len} bytes (max {CLIPBOARD_TEXT_MAX_BYTES})"
        ));
    }
    Ok(())
}

/// C3 (F7): the seed must go to the session the frontend thinks it is
/// talking to. `control_sender` is a single global slot — a device switch
/// between the frontend's render and this command could otherwise seed the
/// WRONG paired device. The frontend passes `session.deviceSerial`, the
/// same verbatim string both start paths store into `active_serial`
/// (`start_raw_session` on USB, `connect_wifi` on WiFi), so the comparison
/// is same-source for both transports. Mismatch (or no live session) fails
/// closed: no send, no audit row.
async fn ensure_active_serial(state: &SessionState, serial: &str) -> Result<(), String> {
    if state.active_serial.lock().await.as_deref() != Some(serial) {
        return Err("no active session for this device".into());
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn send_clipboard(
    serial: String,
    text: String,
    state: State<'_, SessionState>,
    database_state: State<'_, Arc<DatabaseState>>,
) -> Result<(), String> {
    require_sas_verified(&state).await?;
    // Destination guard (F7): refuse a serial that isn't the live session's
    // so a device-switch race can't seed the wrong paired device.
    ensure_active_serial(&state, &serial).await?;

    // Fail closed BEFORE anything is built for the wire (F3 extract).
    validate_clipboard_text(&text)?;

    let result = {
        let sender = state.control_sender.lock().await;
        let sender = sender.as_ref().ok_or("no active session")?;
        sender
            .send_control_event(&ControlEvent::Clipboard(ClipboardEvent { text }))
            .await
    };
    if result.is_ok() {
        // Audit row = session/time/type only (kind "clipboard") — the text is
        // never recorded, same default-off control_events opt-in as the other
        // input commands.
        record_control_event_if_enabled(&database_state, &state, "clipboard").await;
    }
    result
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
