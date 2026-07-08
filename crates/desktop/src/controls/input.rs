use crate::render::{compute_render_rect, Rotation, ScaleMode};

/// Map canvas-relative pixel coordinates to device screen coordinates,
/// inverting the letterbox transform done by `compute_render_rect`.
pub fn map_touch_coords(
    canvas_x: f32,
    canvas_y: f32,
    canvas_w: u32,
    canvas_h: u32,
    frame_w: u32,
    frame_h: u32,
    scale: ScaleMode,
) -> (f32, f32) {
    if frame_w == 0 || frame_h == 0 {
        return (canvas_x, canvas_y);
    }

    let (render_x, render_y, render_w, render_h) = compute_render_rect(
        canvas_w, canvas_h, frame_w, frame_h, scale, Rotation::Deg0,
    );

    if render_w == 0 || render_h == 0 {
        return (canvas_x, canvas_y);
    }

    // Canvas coords relative to the rendered video rect
    let rel_x = canvas_x - render_x as f32;
    let rel_y = canvas_y - render_y as f32;

    // Clamp to video rect
    let rel_x = rel_x.clamp(0.0, render_w as f32);
    let rel_y = rel_y.clamp(0.0, render_h as f32);

    // Scale to device coordinates
    let dev_x = (rel_x / render_w as f32) * frame_w as f32;
    let dev_y = (rel_y / render_h as f32) * frame_h as f32;

    (dev_x.clamp(0.0, frame_w as f32), dev_y.clamp(0.0, frame_h as f32))
}

/// Map a browser `KeyboardEvent.code` string to an Android keycode.
/// Returns `None` for unmapped keys.
// ponytail: common keys only; expand as needed
pub fn map_keycode(code: &str) -> Option<u32> {
    Some(match code {
        "KeyA" | "KeyB" | "KeyC" | "KeyD" | "KeyE" | "KeyF" | "KeyG"
        | "KeyH" | "KeyI" | "KeyJ" | "KeyK" | "KeyL" | "KeyM" | "KeyN"
        | "KeyO" | "KeyP" | "KeyQ" | "KeyR" | "KeyS" | "KeyT" | "KeyU"
        | "KeyV" | "KeyW" | "KeyX" | "KeyY" | "KeyZ" => {
            29 + (code.as_bytes()[3] - b'A') as u32
        }
        "Digit0" | "Digit1" | "Digit2" | "Digit3" | "Digit4"
        | "Digit5" | "Digit6" | "Digit7" | "Digit8" | "Digit9" => {
            7 + (code.as_bytes()[5] - b'0') as u32
        }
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
    fn test_map_touch_center_fit() {
        // 1920x1080 frame letterboxed into 1280x720 canvas
        let (x, y) = map_touch_coords(
            640.0, 360.0, 1280, 720, 1920, 1080, ScaleMode::Fit,
        );
        // At fit with same aspect ratio, canvas center = frame center
        assert!((x - 960.0).abs() < 1.0);
        assert!((y - 540.0).abs() < 1.0);
    }

    #[test]
    fn test_map_touch_top_left_fit() {
        let (x, y) = map_touch_coords(
            0.0, 0.0, 1280, 720, 1920, 1080, ScaleMode::Fit,
        );
        assert!((x - 0.0).abs() < 1.0);
        assert!((y - 0.0).abs() < 1.0);
    }

    #[test]
    fn test_map_touch_outside_clamped() {
        // Touch outside rendered rect is clamped to device edges
        let (x, y) = map_touch_coords(
            -100.0, -100.0, 1280, 720, 1920, 1080, ScaleMode::Fit,
        );
        assert!(x >= 0.0);
        assert!(y >= 0.0);
    }

    #[test]
    fn test_map_touch_wide_aspect() {
        // 16:9 frame in a 4:3 canvas → letterboxed horizontally
        let (x, y) = map_touch_coords(
            0.0, 0.0, 800, 600, 1920, 1080, ScaleMode::Fit,
        );
        assert!(x >= 0.0 && y >= 0.0);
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
}