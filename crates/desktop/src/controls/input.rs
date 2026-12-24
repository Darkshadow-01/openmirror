/// Map canvas-relative coordinates to device frame coordinates.
///
/// Contract: the canvas element exactly equals the device frame (canvas ≡ device
/// rect) — bezel, backdrop, and viewport never enter the equation. The mapping is
/// the pure proportional scale `dev = (canvas_coord / canvas_size) * frame_size`,
/// clamped to `[0, frame_size]`.
///
/// Inputs are CSS pixels: `canvas_x`/`canvas_y` relative to the canvas element,
/// `canvas_w`/`canvas_h` the canvas CSS size. DPR/backing-store size never enters.
///
/// If any canvas or frame dimension is zero there is no defined scale, or a
/// coordinate is non-finite (NaN would survive `clamp` and reach the control
/// channel); returns `(0.0, 0.0)` rather than NaN/inf.
pub fn map_touch_coords(
    canvas_x: f32,
    canvas_y: f32,
    canvas_w: u32,
    canvas_h: u32,
    frame_w: u32,
    frame_h: u32,
) -> (f32, f32) {
    if canvas_w == 0
        || canvas_h == 0
        || frame_w == 0
        || frame_h == 0
        || !canvas_x.is_finite()
        || !canvas_y.is_finite()
    {
        return (0.0, 0.0);
    }

    let dev_x = (canvas_x / canvas_w as f32) * frame_w as f32;
    let dev_y = (canvas_y / canvas_h as f32) * frame_h as f32;

    (
        dev_x.clamp(0.0, frame_w as f32),
        dev_y.clamp(0.0, frame_h as f32),
    )
}

/// Android `KeyEvent` meta-state bits accepted in `KeyEvent.modifiers`:
/// shift/alt/sym/function, left/right variants, ctrl, meta, and caps/num/scroll
/// lock. Mirrors `KEY_META_MASK` in the Android injector (fail-closed).
pub const KEY_META_MASK: u32 = 0x7770FF;

/// True when every modifier bit is an allowed Android meta-state bit.
pub fn is_valid_modifier_state(modifiers: u32) -> bool {
    modifiers & !KEY_META_MASK == 0
}

/// Map a browser `KeyboardEvent.code` string to an Android keycode.
/// Returns `None` for unmapped keys.
pub fn map_keycode(code: &str) -> Option<u32> {
    Some(match code {
        "KeyA" | "KeyB" | "KeyC" | "KeyD" | "KeyE" | "KeyF" | "KeyG" | "KeyH" | "KeyI" | "KeyJ"
        | "KeyK" | "KeyL" | "KeyM" | "KeyN" | "KeyO" | "KeyP" | "KeyQ" | "KeyR" | "KeyS"
        | "KeyT" | "KeyU" | "KeyV" | "KeyW" | "KeyX" | "KeyY" | "KeyZ" => {
            29 + (code.as_bytes()[3] - b'A') as u32
        }
        "Digit0" | "Digit1" | "Digit2" | "Digit3" | "Digit4" | "Digit5" | "Digit6" | "Digit7"
        | "Digit8" | "Digit9" => 7 + (code.as_bytes()[5] - b'0') as u32,
        "F1" => 131,
        "F2" => 132,
        "F3" => 133,
        "F4" => 134,
        "F5" => 135,
        "F6" => 136,
        "F7" => 137,
        "F8" => 138,
        "F9" => 139,
        "F10" => 140,
        "F11" => 141,
        "F12" => 142,
        "Enter" => 66,
        "NumpadEnter" => 160,
        "Backspace" => 67,
        "Tab" => 61,
        "Space" => 62,
        "Escape" => 111,
        "Delete" => 112,
        "Insert" => 124,
        "ShiftLeft" => 59,
        "ShiftRight" => 60,
        "ControlLeft" => 113,
        "ControlRight" => 114,
        "AltLeft" => 57,
        "AltRight" => 58,
        "MetaLeft" | "OSLeft" => 117,
        "MetaRight" | "OSRight" => 118,
        "CapsLock" => 115,
        "NumLock" => 143,
        "ScrollLock" => 116,
        "PrintScreen" => 120,
        "Pause" => 121,
        "ContextMenu" => 82,
        "ArrowLeft" => 21,
        "ArrowRight" => 22,
        "ArrowUp" => 19,
        "ArrowDown" => 20,
        "Home" => 122,
        "End" => 123,
        "PageUp" => 92,
        "PageDown" => 93,
        "Comma" => 55,
        "Period" => 56,
        "Minus" => 69,
        "Equal" => 70,
        "Slash" => 76,
        "Semicolon" => 74,
        "Quote" => 75,
        "BracketLeft" => 71,
        "BracketRight" => 72,
        "Backslash" | "IntlBackslash" => 73,
        "IntlRo" => 217,
        "IntlYen" => 216,
        "Backquote" => 68,
        "Numpad0" => 144,
        "Numpad1" => 145,
        "Numpad2" => 146,
        "Numpad3" => 147,
        "Numpad4" => 148,
        "Numpad5" => 149,
        "Numpad6" => 150,
        "Numpad7" => 151,
        "Numpad8" => 152,
        "Numpad9" => 153,
        "NumpadDivide" => 154,
        "NumpadMultiply" => 155,
        "NumpadSubtract" => 156,
        "NumpadAdd" => 157,
        "NumpadDecimal" => 158,
        "NumpadComma" => 159,
        "NumpadEqual" => 161,
        "MediaPlayPause" => 85,
        "MediaStop" => 86,
        "MediaTrackNext" => 87,
        "MediaTrackPrevious" => 88,
        "MediaRewind" => 89,
        "MediaFastForward" => 90,
        "AudioVolumeMute" => 164,
        "AudioVolumeDown" => 25,
        "AudioVolumeUp" => 24,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_touch_center() {
        // Canvas ≡ frame: canvas center = frame center
        let (x, y) = map_touch_coords(640.0, 360.0, 1280, 720, 1920, 1080);
        assert!((x - 960.0).abs() < 1.0);
        assert!((y - 540.0).abs() < 1.0);
    }

    #[test]
    fn test_map_touch_top_left() {
        let (x, y) = map_touch_coords(0.0, 0.0, 1280, 720, 1920, 1080);
        assert!((x - 0.0).abs() < 1.0);
        assert!((y - 0.0).abs() < 1.0);
    }

    #[test]
    fn test_map_touch_outside_clamped() {
        // Coords outside the canvas are clamped to the frame edges
        let (x, y) = map_touch_coords(2000.0, 900.0, 1280, 720, 1920, 1080);
        assert!((x - 1920.0).abs() < 1.0);
        assert!((y - 1080.0).abs() < 1.0);
    }

    #[test]
    fn test_map_touch_aspect_mismatch_scales_proportionally() {
        // Under canvas ≡ frame there is no letterbox: a canvas whose aspect
        // differs from the frame still scales as a pure ratio, so the canvas
        // bottom-right corner maps to the frame bottom-right corner.
        let (x, y) = map_touch_coords(800.0, 600.0, 800, 600, 1920, 1080);
        assert!((x - 1920.0).abs() < 1.0);
        assert!((y - 1080.0).abs() < 1.0);
    }

    #[test]
    fn test_map_touch_corners_and_center() {
        let (w, h, fw, fh) = (1280.0f32, 720.0f32, 1080.0f32, 2400.0f32);
        let cases = [
            (0.0, 0.0, 0.0, 0.0),
            (w, 0.0, fw, 0.0),
            (0.0, h, 0.0, fh),
            (w, h, fw, fh),
            (w / 2.0, h / 2.0, fw / 2.0, fh / 2.0),
        ];
        for (cx, cy, ex, ey) in cases {
            let (x, y) = map_touch_coords(cx, cy, w as u32, h as u32, fw as u32, fh as u32);
            assert!((x - ex).abs() < 1.0, "x: {x} vs {ex}");
            assert!((y - ey).abs() < 1.0, "y: {y} vs {ey}");
        }
    }

    #[test]
    fn test_map_touch_negative_clamped() {
        let (x, y) = map_touch_coords(-100.0, -50.0, 1280, 720, 1920, 1080);
        assert_eq!((x, y), (0.0, 0.0));
    }

    #[test]
    fn test_map_touch_zero_size_returns_origin() {
        assert_eq!(
            map_touch_coords(100.0, 100.0, 0, 720, 1920, 1080),
            (0.0, 0.0)
        );
        assert_eq!(
            map_touch_coords(100.0, 100.0, 1280, 0, 1920, 1080),
            (0.0, 0.0)
        );
        assert_eq!(
            map_touch_coords(100.0, 100.0, 1280, 720, 0, 1080),
            (0.0, 0.0)
        );
        assert_eq!(
            map_touch_coords(100.0, 100.0, 1280, 720, 1920, 0),
            (0.0, 0.0)
        );
    }

    #[test]
    fn test_map_touch_non_finite_returns_origin() {
        // NaN would survive f32::clamp — must never reach the control channel.
        // ±Inf (reachable via JSON for out-of-magnitude values like 1e39) is
        // treated the same: garbage in → origin, not a phantom edge tap.
        assert_eq!(
            map_touch_coords(f32::NAN, 100.0, 1280, 720, 1920, 1080),
            (0.0, 0.0)
        );
        assert_eq!(
            map_touch_coords(100.0, f32::NAN, 1280, 720, 1920, 1080),
            (0.0, 0.0)
        );
        assert_eq!(
            map_touch_coords(f32::INFINITY, f32::NEG_INFINITY, 1280, 720, 1920, 1080),
            (0.0, 0.0)
        );
    }

    #[test]
    fn test_map_touch_rotated_frames_preserve_proportional_edges() {
        // Portrait canvas → landscape device (device rotated 90°): center and
        // corners still map proportionally to the rotated frame dimensions.
        let (x, y) = map_touch_coords(270.0, 480.0, 540, 960, 2400, 1080);
        assert!((x - 1200.0).abs() < 1.0);
        assert!((y - 540.0).abs() < 1.0);
        let (x, y) = map_touch_coords(540.0, 0.0, 540, 960, 2400, 1080);
        assert!((x - 2400.0).abs() < 1.0);
        assert_eq!(y, 0.0);

        // Landscape canvas → portrait device (rotation back): same contract.
        let (x, y) = map_touch_coords(960.0, 540.0, 960, 540, 1080, 2400);
        assert!((x - 1080.0).abs() < 1.0);
        assert!((y - 2400.0).abs() < 1.0);
    }

    #[test]
    fn test_map_touch_extreme_finite_values_clamp_to_edges() {
        // Out-of-range but finite coordinates must clamp, never overflow into
        // NaN/±Inf on the control channel.
        let (x, y) = map_touch_coords(f32::MAX, f32::MIN, 1, 1, 1080, 2400);
        assert_eq!((x, y), (1080.0, 0.0));
    }

    #[test]
    fn test_map_touch_dpr_independent() {
        // Mapping is a pure CSS-px ratio: the same point expressed in CSS px
        // (DPR 1) and in backing-store px (DPR 3) scales identically — the
        // backing-store size never enters the equation.
        let css = map_touch_coords(135.0, 600.0, 540, 1200, 1080, 2400);
        let backing = map_touch_coords(405.0, 1800.0, 1620, 3600, 1080, 2400);
        assert_eq!(css, backing);
        assert!((css.0 - 270.0).abs() < 1.0);
        assert!((css.1 - 1200.0).abs() < 1.0);
    }

    #[test]
    fn test_keycode_letters() {
        assert_eq!(map_keycode("KeyA"), Some(29));
        assert_eq!(map_keycode("KeyZ"), Some(54));
    }

    #[test]
    fn test_keycode_digits() {
        assert_eq!(map_keycode("Digit0"), Some(7));
        assert_eq!(map_keycode("Digit9"), Some(16));
    }

    #[test]
    fn test_keycode_special() {
        assert_eq!(map_keycode("Enter"), Some(66));
        assert_eq!(map_keycode("Space"), Some(62));
    }

    #[test]
    fn test_keycode_unmapped() {
        assert_eq!(map_keycode("NotAKey"), None);
        assert_eq!(map_keycode("Unidentified"), None);
    }

    #[test]
    fn test_keycode_complete_printable_modifiers_nav_and_numpad() {
        assert_eq!(map_keycode("F1"), Some(131));
        assert_eq!(map_keycode("F12"), Some(142));
        assert_eq!(map_keycode("Escape"), Some(111));
        assert_eq!(map_keycode("Insert"), Some(124));
        assert_eq!(map_keycode("Delete"), Some(112));
        assert_eq!(map_keycode("ShiftRight"), Some(60));
        assert_eq!(map_keycode("AltRight"), Some(58));
        assert_eq!(map_keycode("ControlRight"), Some(114));
        assert_eq!(map_keycode("MetaLeft"), Some(117));
        assert_eq!(map_keycode("MetaRight"), Some(118));
        assert_eq!(map_keycode("CapsLock"), Some(115));
        assert_eq!(map_keycode("NumLock"), Some(143));
        assert_eq!(map_keycode("ScrollLock"), Some(116));
        assert_eq!(map_keycode("PrintScreen"), Some(120));
        assert_eq!(map_keycode("Pause"), Some(121));
        assert_eq!(map_keycode("ArrowUp"), Some(19));
        assert_eq!(map_keycode("ArrowDown"), Some(20));
        assert_eq!(map_keycode("ArrowLeft"), Some(21));
        assert_eq!(map_keycode("ArrowRight"), Some(22));
        assert_eq!(map_keycode("End"), Some(123));
        assert_eq!(map_keycode("PageUp"), Some(92));
        assert_eq!(map_keycode("PageDown"), Some(93));
        assert_eq!(map_keycode("Semicolon"), Some(74));
        assert_eq!(map_keycode("IntlBackslash"), Some(73));
        assert_eq!(map_keycode("IntlRo"), Some(217));
        assert_eq!(map_keycode("IntlYen"), Some(216));
        assert_eq!(map_keycode("Numpad0"), Some(144));
        assert_eq!(map_keycode("Numpad9"), Some(153));
        assert_eq!(map_keycode("NumpadDivide"), Some(154));
        assert_eq!(map_keycode("NumpadEnter"), Some(160));
        assert_eq!(map_keycode("MediaPlayPause"), Some(85));
        assert_eq!(map_keycode("MediaTrackNext"), Some(87));
        assert_eq!(map_keycode("AudioVolumeUp"), Some(24));
    }

    #[test]
    fn test_modifier_state_mask_matches_android_keyevent_bits() {
        assert!(is_valid_modifier_state(0));
        assert!(is_valid_modifier_state(0x7770FF));
        assert!(is_valid_modifier_state(0x1000 | 0x1));
        assert!(!is_valid_modifier_state(0x800000));
        assert!(!is_valid_modifier_state(u32::MAX));
    }

    #[test]
    fn test_keycode_all_printable_keys_map_to_android_keycodes() {
        for (i, letter) in (b'A'..=b'Z').enumerate() {
            assert_eq!(
                map_keycode(&format!("Key{}", letter as char)),
                Some(29 + i as u32)
            );
        }
        for digit in 0..=9u32 {
            assert_eq!(
                map_keycode(&format!("Digit{digit}")),
                Some(7 + digit)
            );
        }
        let punctuation = [
            ("Enter", 66),
            ("Backspace", 67),
            ("Space", 62),
            ("Delete", 112),
            ("Insert", 124),
            ("Tab", 61),
            ("Comma", 55),
            ("Period", 56),
            ("Minus", 69),
            ("Equal", 70),
            ("Slash", 76),
            ("Semicolon", 74),
            ("Quote", 75),
            ("BracketLeft", 71),
            ("BracketRight", 72),
            ("Backslash", 73),
            ("Backquote", 68),
            ("IntlBackslash", 73),
            ("IntlRo", 217),
            ("IntlYen", 216),
            ("NumpadDecimal", 158),
            ("NumpadComma", 159),
            ("NumpadEqual", 161),
            ("NumpadDivide", 154),
            ("NumpadMultiply", 155),
            ("NumpadSubtract", 156),
            ("NumpadAdd", 157),
        ];
        for (code, keycode) in punctuation {
            assert_eq!(map_keycode(code), Some(keycode), "{code}");
        }
        for digit in 0..=9u32 {
            assert_eq!(
                map_keycode(&format!("Numpad{digit}")),
                Some(144 + digit)
            );
        }
    }

    #[test]
    fn test_keycode_home_is_text_cursor_not_system_nav() {
        // U2 modifier guard: DOM "Home" keeps KEYCODE_MOVE_HOME (122 — cursor
        // to line start, Shift+Home selection). System Home (3) rides the
        // separate `send_keycode` path for the bare key — remapping this
        // table would eject users to the launcher mid-edit.
        assert_eq!(map_keycode("Home"), Some(122));
    }
}
