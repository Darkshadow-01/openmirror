// Input event types: Touch, Key, Scroll, Rotate, Rekey, Clipboard, Text,
// MultiTouch, DeviceControl, InputMode, RelativeMouse.
// Variant tags are the bincode declaration index and MUST NOT be renumbered
// (post-G0 no-renumbering rule): 0..=10 are append-only on the wire.

use crate::error::ProtocolError;
use serde::{Deserialize, Serialize};

/// Maximum UTF-8 byte length of a clipboard payload (inclusive).
pub const CLIPBOARD_TEXT_MAX_BYTES: usize = 262_144;

/// Maximum UTF-8 byte length of a bounded text-input payload (inclusive).
pub const TEXT_INPUT_MAX_BYTES: usize = 4096;
/// Append-only ControlEvent::MultiTouch variant tag (bincode u32).
pub const MULTI_TOUCH_VARIANT: u32 = 7;
/// Append-only ControlEvent::DeviceControl variant tag (bincode u32).
pub const DEVICE_CONTROL_VARIANT: u32 = 8;
/// Append-only ControlEvent::InputMode variant tag (bincode u32).
pub const INPUT_MODE_VARIANT: u32 = 9;
/// Append-only ControlEvent::RelativeMouse variant tag (bincode u32).
pub const RELATIVE_MOUSE_VARIANT: u32 = 10;
/// Maximum pointers carried by one MultiTouch event (Android touchscreen cap).
pub const MULTI_TOUCH_MAX_POINTERS: usize = 10;
/// Inclusive pointer-id bound (Android MotionEvent pointer ids are 0..=31).
pub const MULTI_TOUCH_MAX_POINTER_ID: i32 = 31;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchAction {
    Down = 0,
    Up = 1,
    Move = 2,
    Cancel = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyAction {
    Down = 0,
    Up = 1,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TouchEvent {
    pub pointer_id: i32,
    pub action: TouchAction,
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub timestamp_us: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEvent {
    pub keycode: u32,
    pub action: KeyAction,
    pub character: Option<char>,
    pub modifiers: u32,
    pub timestamp_us: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScrollEvent {
    pub hscroll: f32,
    pub vscroll: f32,
    pub timestamp_us: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotateEvent {
    pub rotation: i32,
    pub timestamp_us: u64,
}

/// Key rotation event. Sent encrypted under current epoch's key.
/// Both sides re-derive keys from shared_secret + new_epoch independently.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RekeyEvent {
    pub new_epoch: u32,
}

/// Desktop→device clipboard text (append-only variant 5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardEvent {
    pub text: String,
}

/// Desktop→device bounded Unicode text input (append-only variant 6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEvent {
    pub text: String,
}

/// One pointer sample inside a MultiTouch event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TouchPointer {
    pub pointer_id: i32,
    pub action: TouchAction,
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

/// Desktop→device multi-pointer touch frame (append-only variant 7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MultiTouchEvent {
    pub pointers: Vec<TouchPointer>,
    pub timestamp_us: u64,
}

/// Trusted device hardware controls (append-only variant 8). Actions are
/// kind-only; no user content travels with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceControlAction {
    ScreenOff = 0,
    StayAwakeOn = 1,
    StayAwakeOff = 2,
    Power = 3,
    VolumeUp = 4,
    VolumeDown = 5,
}

impl DeviceControlAction {
    pub fn parse(action: &str) -> Option<Self> {
        match action {
            "screen_off" => Some(Self::ScreenOff),
            "stay_awake_on" => Some(Self::StayAwakeOn),
            "stay_awake_off" => Some(Self::StayAwakeOff),
            "power" => Some(Self::Power),
            "volume_up" => Some(Self::VolumeUp),
            "volume_down" => Some(Self::VolumeDown),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceControlEvent {
    pub action: DeviceControlAction,
    pub timestamp_us: u64,
}

/// Optional input transport selected for an authorized session (append-only
/// variant 9). Uhid asks the shell helper for a physical HID keyboard/mouse
/// exposed through `/dev/uhid`; Injected restores normal InputManager injection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputMode {
    Injected = 0,
    Uhid = 1,
}

impl InputMode {
    pub fn parse(mode: &str) -> Option<Self> {
        match mode {
            "injected" => Some(Self::Injected),
            "uhid" => Some(Self::Uhid),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputModeEvent {
    pub mode: InputMode,
    pub timestamp_us: u64,
}

/// Relative mouse movement + button bitmap (append-only variant 10). dx/dy are
/// relative deltas in the signed 16-bit HID range; `buttons` is the 8-button
/// HID bitmap (bit 0 left, 1 right, 2 middle, 3 back, 4 forward).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelativeMouseEvent {
    pub dx: i16,
    pub dy: i16,
    pub buttons: u8,
    pub timestamp_us: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ControlEvent {
    Touch(TouchEvent),
    Key(KeyEvent),
    Scroll(ScrollEvent),
    Rotate(RotateEvent),
    Rekey(RekeyEvent),
    Clipboard(ClipboardEvent),
    Text(TextEvent),
    MultiTouch(MultiTouchEvent),
    DeviceControl(DeviceControlEvent),
    InputMode(InputModeEvent),
    RelativeMouse(RelativeMouseEvent),
}

/// Fail-closed multi-touch validation: 1..=10 pointers, unique pointer ids in
/// 0..=31, finite non-negative coordinates, finite pressure in 0..=1.
pub fn validate_multi_touch_event(event: &MultiTouchEvent) -> Result<(), ProtocolError> {
    if event.pointers.is_empty() || event.pointers.len() > MULTI_TOUCH_MAX_POINTERS {
        return Err(ProtocolError::InvalidFrame(
            "multi-touch pointer count out of bounds".into(),
        ));
    }
    let mut seen = [false; (MULTI_TOUCH_MAX_POINTER_ID + 1) as usize];
    for pointer in &event.pointers {
        if !(0..=MULTI_TOUCH_MAX_POINTER_ID).contains(&pointer.pointer_id) {
            return Err(ProtocolError::InvalidFrame(
                "multi-touch pointer id out of bounds".into(),
            ));
        }
        let slot = &mut seen[pointer.pointer_id as usize];
        if *slot {
            return Err(ProtocolError::InvalidFrame(
                "duplicate multi-touch pointer id".into(),
            ));
        }
        *slot = true;
        if !pointer.x.is_finite() || !pointer.y.is_finite() || pointer.x < 0.0 || pointer.y < 0.0 {
            return Err(ProtocolError::InvalidFrame(
                "multi-touch coordinates must be finite and non-negative".into(),
            ));
        }
        if !pointer.pressure.is_finite() || !(0.0..=1.0).contains(&pointer.pressure) {
            return Err(ProtocolError::InvalidFrame(
                "multi-touch pressure out of bounds".into(),
            ));
        }
    }
    Ok(())
}

/// Parse a decrypted ControlEvent variant 7 payload fail-closed: bounds are
/// checked before allocation and exact length is required.
pub fn parse_multi_touch_event(bytes: &[u8]) -> Result<MultiTouchEvent, ProtocolError> {
    if bytes.len() < 4 {
        return Err(ProtocolError::InvalidFrame(
            "truncated multi-touch event".into(),
        ));
    }
    let variant = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    if variant != MULTI_TOUCH_VARIANT {
        return Err(ProtocolError::InvalidFrame(format!(
            "expected multi-touch variant {MULTI_TOUCH_VARIANT}, got {variant}"
        )));
    }
    let consumed = preflight_control_event(bytes)?;
    if consumed != bytes.len() {
        return Err(ProtocolError::InvalidFrame(
            "trailing bytes after multi-touch event".into(),
        ));
    }
    match bincode::deserialize::<ControlEvent>(bytes)
        .map_err(|e| ProtocolError::InvalidFrame(e.to_string()))?
    {
        ControlEvent::MultiTouch(event) => {
            validate_multi_touch_event(&event)?;
            Ok(event)
        }
        _ => Err(ProtocolError::InvalidFrame(
            "expected multi-touch event".into(),
        )),
    }
}

/// Fail-closed clipboard validation: non-empty, UTF-8 byte length <= cap.
pub fn validate_clipboard_text(text: &str) -> Result<(), ProtocolError> {
    if text.is_empty() {
        return Err(ProtocolError::InvalidFrame(
            "clipboard text must not be empty".into(),
        ));
    }
    if text.len() > CLIPBOARD_TEXT_MAX_BYTES {
        return Err(ProtocolError::InvalidFrame(format!(
            "clipboard text exceeds {CLIPBOARD_TEXT_MAX_BYTES} bytes"
        )));
    }
    Ok(())
}

/// Parse a decrypted ControlEvent bincode payload as variant 5 Clipboard.
/// Length is checked before any allocation and strict UTF-8 is required.
pub fn parse_clipboard_event(bytes: &[u8]) -> Result<String, ProtocolError> {
    if bytes.len() < 12 {
        return Err(ProtocolError::InvalidFrame(
            "truncated clipboard event".into(),
        ));
    }
    let variant = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    if variant != 5 {
        return Err(ProtocolError::InvalidFrame(format!(
            "expected clipboard variant 5, got {variant}"
        )));
    }
    let len = u64::from_le_bytes(bytes[4..12].try_into().unwrap());
    if len == 0 || len > CLIPBOARD_TEXT_MAX_BYTES as u64 {
        return Err(ProtocolError::InvalidFrame(
            "clipboard text length out of bounds".into(),
        ));
    }
    let len = len as usize;
    if bytes.len() != 12 + len {
        return Err(ProtocolError::InvalidFrame(
            "clipboard event length mismatch".into(),
        ));
    }
    let text = std::str::from_utf8(&bytes[12..])
        .map_err(|_| ProtocolError::InvalidFrame("clipboard text is not UTF-8".into()))?;
    Ok(text.to_string())
}

/// Lowercase hex SHA-256 of the UTF-8 clipboard text, for the §4 echo-loop
/// guard (volatile in memory only; never persisted).
pub fn clipboard_text_sha256_hex(text: &str) -> String {
    hex::encode(ring::digest::digest(&ring::digest::SHA256, text.as_bytes()).as_ref())
}

/// Allocation-free preflight of a bincode ControlEvent. Returns consumed bytes.
/// Used before `bincode::deserialize` so hostile length prefixes cannot make
/// serde allocate an oversized String/Vec first.
pub(crate) fn preflight_control_event(bytes: &[u8]) -> Result<usize, ProtocolError> {
    let need = |n: usize, have: usize| -> Result<(), ProtocolError> {
        if have < n {
            Err(ProtocolError::InvalidFrame(
                "truncated control event".into(),
            ))
        } else {
            Ok(())
        }
    };
    need(4, bytes.len())?;
    let variant = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let consumed = match variant {
        0 => {
            // Touch: pointer_id i32, action enum, x/y/pressure f32, timestamp u64
            need(32, bytes.len())?;
            let action = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
            if action > 3 {
                return Err(ProtocolError::InvalidFrame("invalid TouchAction".into()));
            }
            32
        }
        1 => {
            // Key: keycode u32, action enum, Option<char>, modifiers u32, timestamp u64
            need(21, bytes.len())?;
            let action = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
            if action > 1 {
                return Err(ProtocolError::InvalidFrame("invalid KeyAction".into()));
            }
            let has_char = bytes[12];
            match has_char {
                0 => {
                    need(25, bytes.len())?;
                    25
                }
                1 => {
                    // bincode char = raw UTF-8 (1..=4 bytes), no length prefix.
                    let lead = bytes[13];
                    let width = match lead {
                        0x00..=0x7F => 1,
                        0xC2..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        0xF0..=0xF4 => 4,
                        _ => {
                            return Err(ProtocolError::InvalidFrame("invalid char".into()));
                        }
                    };
                    need(25 + width, bytes.len())?;
                    let raw = &bytes[13..13 + width];
                    let decoded = std::str::from_utf8(raw)
                        .map_err(|_| ProtocolError::InvalidFrame("invalid char".into()))?;
                    if decoded.chars().count() != 1 {
                        return Err(ProtocolError::InvalidFrame("invalid char".into()));
                    }
                    25 + width
                }
                _ => {
                    return Err(ProtocolError::InvalidFrame(
                        "invalid Option<char> tag".into(),
                    ))
                }
            }
        }
        2 => {
            need(20, bytes.len())?;
            20
        }
        3 => {
            need(16, bytes.len())?;
            16
        }
        4 => {
            need(8, bytes.len())?;
            8
        }
        5 => {
            need(12, bytes.len())?;
            let len = u64::from_le_bytes(bytes[4..12].try_into().unwrap());
            if len == 0 || len > CLIPBOARD_TEXT_MAX_BYTES as u64 {
                return Err(ProtocolError::InvalidFrame(
                    "clipboard text length out of bounds".into(),
                ));
            }
            let total = 12usize
                .checked_add(len as usize)
                .ok_or_else(|| ProtocolError::InvalidFrame("clipboard length overflow".into()))?;
            need(total, bytes.len())?;
            std::str::from_utf8(&bytes[12..total])
                .map_err(|_| ProtocolError::InvalidFrame("clipboard text is not UTF-8".into()))?;
            total
        }
        6 => {
            // Text: 1..=TEXT_INPUT_MAX_BYTES strict UTF-8 bytes, checked before
            // any String allocation.
            need(12, bytes.len())?;
            let len = u64::from_le_bytes(bytes[4..12].try_into().unwrap());
            if len == 0 || len > TEXT_INPUT_MAX_BYTES as u64 {
                return Err(ProtocolError::InvalidFrame(
                    "text input length out of bounds".into(),
                ));
            }
            let total = 12usize
                .checked_add(len as usize)
                .ok_or_else(|| ProtocolError::InvalidFrame("text input length overflow".into()))?;
            need(total, bytes.len())?;
            std::str::from_utf8(&bytes[12..total])
                .map_err(|_| ProtocolError::InvalidFrame("text input is not UTF-8".into()))?;
            total
        }
        7 => {
            // MultiTouch: variant 7, count u64, count * 20-byte pointers, timestamp u64.
            need(12, bytes.len())?;
            let count = u64::from_le_bytes(bytes[4..12].try_into().unwrap());
            if count == 0 || count > MULTI_TOUCH_MAX_POINTERS as u64 {
                return Err(ProtocolError::InvalidFrame(
                    "multi-touch pointer count out of bounds".into(),
                ));
            }
            let count = count as usize;
            let pointers_len = count
                .checked_mul(20)
                .ok_or_else(|| ProtocolError::InvalidFrame("multi-touch length overflow".into()))?;
            let total = 12usize
                .checked_add(pointers_len)
                .and_then(|n| n.checked_add(8))
                .ok_or_else(|| ProtocolError::InvalidFrame("multi-touch length overflow".into()))?;
            need(total, bytes.len())?;
            let mut seen = [false; (MULTI_TOUCH_MAX_POINTER_ID + 1) as usize];
            for i in 0..count {
                let off = 12 + i * 20;
                let pointer_id = i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                if !(0..=MULTI_TOUCH_MAX_POINTER_ID).contains(&pointer_id) {
                    return Err(ProtocolError::InvalidFrame(
                        "multi-touch pointer id out of bounds".into(),
                    ));
                }
                let slot = &mut seen[pointer_id as usize];
                if *slot {
                    return Err(ProtocolError::InvalidFrame(
                        "duplicate multi-touch pointer id".into(),
                    ));
                }
                *slot = true;
                let action = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
                if action > 3 {
                    return Err(ProtocolError::InvalidFrame("invalid TouchAction".into()));
                }
                let x = f32::from_le_bytes(bytes[off + 8..off + 12].try_into().unwrap());
                let y = f32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap());
                let pressure = f32::from_le_bytes(bytes[off + 16..off + 20].try_into().unwrap());
                if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
                    return Err(ProtocolError::InvalidFrame(
                        "multi-touch coordinates must be finite and non-negative".into(),
                    ));
                }
                if !pressure.is_finite() || !(0.0..=1.0).contains(&pressure) {
                    return Err(ProtocolError::InvalidFrame(
                        "multi-touch pressure out of bounds".into(),
                    ));
                }
            }

            total
        }
        8 => {
            // DeviceControl: action enum u32, timestamp u64 = 16 bytes.
            need(16, bytes.len())?;
            let action = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
            if action > 5 {
                return Err(ProtocolError::InvalidFrame(
                    "invalid DeviceControlAction".into(),
                ));
            }
            16
        }
        9 => {
            // InputMode: mode enum u32, timestamp u64 = 16 bytes.
            need(16, bytes.len())?;
            let mode = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
            if mode > 1 {
                return Err(ProtocolError::InvalidFrame("invalid InputMode".into()));
            }
            16
        }
        10 => {
            // RelativeMouse: dx i16, dy i16, buttons u8, timestamp u64 = 17 bytes.
            need(17, bytes.len())?;
            17
        }
        _ => {
            return Err(ProtocolError::InvalidFrame(
                "unknown ControlEvent variant".into(),
            ))
        }
    };
    Ok(consumed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_variant_is_index_five() {
        let event = ControlEvent::Clipboard(ClipboardEvent { text: "hi".into() });
        let bytes = bincode::serialize(&event).unwrap();
        assert_eq!(&bytes[..4], &5u32.to_le_bytes());
        assert_eq!(bincode::deserialize::<ControlEvent>(&bytes).unwrap(), event);
    }

    #[test]
    fn clipboard_echo_hash_matches_known_sha256() {
        assert_eq!(
            clipboard_text_sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn text_input_variant_is_index_six() {
        let event = ControlEvent::Text(TextEvent {
            text: "héllo 🚀".into(),
        });
        let bytes = bincode::serialize(&event).unwrap();
        assert_eq!(&bytes[..4], &6u32.to_le_bytes());
        assert_eq!(bincode::deserialize::<ControlEvent>(&bytes).unwrap(), event);
    }

    #[test]
    fn text_input_preflight_rejects_hostile_lengths_and_invalid_utf8() {
        let valid =
            bincode::serialize(&ControlEvent::Text(TextEvent { text: "hi".into() })).unwrap();
        assert_eq!(preflight_control_event(&valid).unwrap(), valid.len());

        let at_cap = bincode::serialize(&ControlEvent::Text(TextEvent {
            text: "a".repeat(TEXT_INPUT_MAX_BYTES),
        }))
        .unwrap();
        assert_eq!(preflight_control_event(&at_cap).unwrap(), at_cap.len());

        let over_cap = bincode::serialize(&ControlEvent::Text(TextEvent {
            text: "a".repeat(TEXT_INPUT_MAX_BYTES + 1),
        }))
        .unwrap();
        assert!(preflight_control_event(&over_cap).is_err());

        let prefix = 6u32.to_le_bytes().to_vec();
        for len in [0u64, TEXT_INPUT_MAX_BYTES as u64 + 1, u64::MAX] {
            let mut hostile = prefix.clone();
            hostile.extend_from_slice(&len.to_le_bytes());
            assert!(
                preflight_control_event(&hostile).is_err(),
                "length {len} must fail before allocation"
            );
        }

        let mut bad_utf8 = 6u32.to_le_bytes().to_vec();
        bad_utf8.extend_from_slice(&2u64.to_le_bytes());
        bad_utf8.extend_from_slice(&[0xC3, 0x28]);
        assert!(preflight_control_event(&bad_utf8).is_err());

        assert!(preflight_control_event(&valid[..valid.len() - 1]).is_err());
    }

    #[test]
    fn device_control_variant_is_index_eight_and_bounded() {
        let event = ControlEvent::DeviceControl(DeviceControlEvent {
            action: DeviceControlAction::ScreenOff,
            timestamp_us: 42,
        });
        let bytes = bincode::serialize(&event).unwrap();
        assert_eq!(DEVICE_CONTROL_VARIANT, 8);
        assert_eq!(&bytes[..4], &8u32.to_le_bytes());
        assert_eq!(bytes.len(), 16);
        assert_eq!(preflight_control_event(&bytes).unwrap(), 16);
        assert_eq!(bincode::deserialize::<ControlEvent>(&bytes).unwrap(), event);

        let mut bad_action = bytes.clone();
        bad_action[4..8].copy_from_slice(&6u32.to_le_bytes());
        assert!(preflight_control_event(&bad_action).is_err());
        assert!(preflight_control_event(&bytes[..15]).is_err());
        assert_eq!(
            DeviceControlAction::parse("screen_off"),
            Some(DeviceControlAction::ScreenOff)
        );
        assert_eq!(DeviceControlAction::parse("bogus"), None);
    }

    #[test]
    fn input_mode_variant_is_index_nine_and_bounded() {
        assert_eq!(INPUT_MODE_VARIANT, 9);
        for mode in [InputMode::Injected, InputMode::Uhid] {
            let event = ControlEvent::InputMode(InputModeEvent {
                mode,
                timestamp_us: 42,
            });
            let bytes = bincode::serialize(&event).unwrap();
            assert_eq!(&bytes[..4], &9u32.to_le_bytes());
            assert_eq!(bytes.len(), 16);
            assert_eq!(preflight_control_event(&bytes).unwrap(), 16);
            assert_eq!(bincode::deserialize::<ControlEvent>(&bytes).unwrap(), event);
        }
        let mut bad_mode = bincode::serialize(&ControlEvent::InputMode(InputModeEvent {
            mode: InputMode::Uhid,
            timestamp_us: 1,
        }))
        .unwrap();
        bad_mode[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert!(preflight_control_event(&bad_mode).is_err());
        assert!(preflight_control_event(&bad_mode[..15]).is_err());
        let valid = bincode::serialize(&ControlEvent::InputMode(InputModeEvent {
            mode: InputMode::Injected,
            timestamp_us: 1,
        }))
        .unwrap();
        assert!(preflight_control_event(&valid[..15]).is_err());
        assert_eq!(InputMode::parse("injected"), Some(InputMode::Injected));
        assert_eq!(InputMode::parse("uhid"), Some(InputMode::Uhid));
        assert_eq!(InputMode::parse("hid"), None);
    }

    #[test]
    fn relative_mouse_variant_is_index_ten_and_exact() {
        assert_eq!(RELATIVE_MOUSE_VARIANT, 10);
        let event = ControlEvent::RelativeMouse(RelativeMouseEvent {
            dx: -32768,
            dy: 32767,
            buttons: 0b0001_0101,
            timestamp_us: 99,
        });
        let bytes = bincode::serialize(&event).unwrap();
        assert_eq!(&bytes[..4], &10u32.to_le_bytes());
        assert_eq!(bytes.len(), 17);
        assert_eq!(preflight_control_event(&bytes).unwrap(), 17);
        assert_eq!(bincode::deserialize::<ControlEvent>(&bytes).unwrap(), event);
        assert!(preflight_control_event(&bytes[..16]).is_err());
    }
}
