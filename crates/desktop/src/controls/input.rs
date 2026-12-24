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

/// Map a browser `KeyboardEvent.code` string to an Android keycode.
/// Returns `None` for unmapped keys.
// ponytail: common keys only; expand as needed
pub fn map_keycode(code: &str) -> Option<u32> {
    Some(match code {
        "KeyA" | "KeyB" | "KeyC" | "KeyD" | "KeyE" | "KeyF" | "KeyG" | "KeyH" | "KeyI" | "KeyJ"
        | "KeyK" | "KeyL" | "KeyM" | "KeyN" | "KeyO" | "KeyP" | "KeyQ" | "KeyR" | "KeyS"
        | "KeyT" | "KeyU" | "KeyV" | "KeyW" | "KeyX" | "KeyY" | "KeyZ" => {
            29 + (code.as_bytes()[3] - b'A') as u32
        }
        "Digit0" | "Digit1" | "Digit2" | "Digit3" | "Digit4" | "Digit5" | "Digit6" | "Digit7"
        | "Digit8" | "Digit9" => 7 + (code.as_bytes()[5] - b'0') as u32,
        "Enter" => 66,
        "Backspace" => 67,
        "Tab" => 61,
        "Space" => 62,
        "Escape" => 131,
        "Delete" => 112,
        "ShiftLeft" | "ShiftRight" => 59,
        "ControlLeft" | "ControlRight" => 113,
        "AltLeft" | "AltRight" => 57,
        "ArrowLeft" => 21,
        "ArrowRight" => 22,
        "ArrowUp" => 19,
        "ArrowDown" => 20,
        "Home" => 122,
        "End" => 123,
        "PageUp" => 92,
        "PageDown" => 93,
        "CapsLock" => 115,
        "Comma" => 55,
        "Period" => 56,
        "Minus" => 69,
        "Equal" => 70,
        "Slash" => 76,
        "Semicolon" => 74,
        "Quote" => 75,
        "BracketLeft" => 71,
        "BracketRight" => 72,
        "Backslash" => 73,
        "Backquote" => 68,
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
        assert_eq!(map_keycode("F1"), None);
        assert_eq!(map_keycode("MediaPlayPause"), None);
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
