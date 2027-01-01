//! Pure mapping from Host Mirror View input to normalized Control events.

use eframe::egui::{Key, Modifiers};
use openmirror_core::wire::{
    ControlEvent, KeyAction, KeyEvent, NavAction, ScrollEvent, TouchAction, TouchEvent,
};

use crate::video::{aspect_fit_rect, aspect_fit_size};

pub const MODIFIER_SHIFT: u32 = 1 << 0;
pub const MODIFIER_CTRL: u32 = 1 << 1;
pub const MODIFIER_ALT: u32 = 1 << 2;
pub const MODIFIER_META: u32 = 1 << 3;

/// Maps a point in the Mirror View area to normalized device coordinates.
/// Returns `None` for points in aspect-fit letterbox/pillarbox bars.
pub fn map_mirror_point(
    frame: (u32, u32),
    area: (f32, f32),
    point: (f32, f32),
) -> Option<(f32, f32)> {
    let (left, top, fit_w, fit_h) = aspect_fit_rect(frame, area);
    if point.0 < left || point.0 > left + fit_w || point.1 < top || point.1 > top + fit_h {
        return None;
    }
    Some((
        ((point.0 - left) / fit_w).clamp(0.0, 1.0),
        ((point.1 - top) / fit_h).clamp(0.0, 1.0),
    ))
}

/// Maps an ongoing drag/up point, clamping outside the fitted frame to its edge.
pub fn map_mirror_point_clamped(
    frame: (u32, u32),
    area: (f32, f32),
    point: (f32, f32),
) -> (f32, f32) {
    let (left, top, fit_w, fit_h) = aspect_fit_rect(frame, area);
    (
        ((point.0 - left) / fit_w).clamp(0.0, 1.0),
        ((point.1 - top) / fit_h).clamp(0.0, 1.0),
    )
}

/// `dx`/`dy` are normalized finger-drag deltas: positive means finger moves right/down.
pub fn scroll_event(
    frame: (u32, u32),
    area: (f32, f32),
    point: (f32, f32),
    delta: (f32, f32),
) -> Option<ScrollEvent> {
    let (x, y) = map_mirror_point(frame, area, point)?;
    let (fit_w, fit_h) = aspect_fit_size(frame, area);
    Some(ScrollEvent {
        x,
        y,
        dx: (delta.0 / fit_w).clamp(-1.0, 1.0),
        dy: (delta.1 / fit_h).clamp(-1.0, 1.0),
    })
}

pub fn modifiers_bits(modifiers: &Modifiers) -> u32 {
    let mut bits = 0;
    if modifiers.shift {
        bits |= MODIFIER_SHIFT;
    }
    if modifiers.ctrl || modifiers.command {
        bits |= MODIFIER_CTRL;
    }
    if modifiers.alt {
        bits |= MODIFIER_ALT;
    }
    if modifiers.mac_cmd {
        bits |= MODIFIER_META;
    }
    bits
}

pub fn android_keycode_for_char(c: char) -> u32 {
    match c {
        '0'..='9' => 7 + (c as u32 - '0' as u32),
        'a'..='z' => 29 + (c as u32 - 'a' as u32),
        'A'..='Z' => 29 + (c as u32 - 'A' as u32),
        ' ' => 62,
        ',' => 55,
        '.' => 56,
        '-' => 69,
        '=' => 70,
        ';' => 74,
        '\'' => 75,
        '/' => 76,
        '`' => 68,
        '[' => 71,
        ']' => 72,
        '\\' => 73,
        '+' => 81,
        _ => 0,
    }
}

pub fn special_key_event(key: Key, pressed: bool, modifiers: &Modifiers) -> Option<KeyEvent> {
    let keycode = match key {
        Key::Enter => 66,
        Key::Backspace => 67,
        Key::Tab => 61,
        Key::Delete => 112,
        Key::ArrowUp => 19,
        Key::ArrowDown => 20,
        Key::ArrowLeft => 21,
        Key::ArrowRight => 22,
        Key::Home => 122,
        Key::End => 123,
        Key::PageUp => 92,
        Key::PageDown => 93,
        Key::Insert => 124,
        _ => return None,
    };
    Some(KeyEvent {
        keycode,
        action: if pressed {
            KeyAction::Down
        } else {
            KeyAction::Up
        },
        character: None,
        modifiers: modifiers_bits(modifiers),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shortcut {
    Control(ControlEvent),
    ToggleMore,
}

pub fn shortcut_for(key: Key, modifiers: &Modifiers) -> Option<Shortcut> {
    let combo = (modifiers.ctrl || modifiers.command || modifiers.mac_cmd) && modifiers.alt;
    if combo {
        let event = match key {
            Key::H => ControlEvent::Nav(NavAction::Home),
            Key::B => ControlEvent::Nav(NavAction::Back),
            Key::R => ControlEvent::Nav(NavAction::Recents),
            Key::L => ControlEvent::Nav(NavAction::Lock),
            Key::O => ControlEvent::Rotate(90),
            Key::M => return Some(Shortcut::ToggleMore),
            Key::N => ControlEvent::Nav(NavAction::Notifications),
            Key::Q => ControlEvent::Nav(NavAction::QuickSettings),
            Key::ArrowUp => ControlEvent::VolumeUp,
            Key::ArrowDown => ControlEvent::VolumeDown,
            _ => return None,
        };
        return Some(Shortcut::Control(event));
    }
    if key == Key::Escape && !modifiers.ctrl && !modifiers.alt && !modifiers.shift {
        return Some(Shortcut::Control(ControlEvent::Nav(NavAction::Back)));
    }
    None
}

pub fn touch_event(action: TouchAction, x: f32, y: f32) -> ControlEvent {
    ControlEvent::Touch(TouchEvent {
        pointer_id: 0,
        action,
        x,
        y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: (f32, f32), b: (f32, f32)) {
        assert!((a.0 - b.0).abs() < 1e-5, "{a:?} != {b:?}");
        assert!((a.1 - b.1).abs() < 1e-5, "{a:?} != {b:?}");
    }

    #[test]
    fn same_aspect_maps_proportionally() {
        let p = map_mirror_point((720, 1280), (360.0, 640.0), (180.0, 320.0)).unwrap();
        approx(p, (0.5, 0.5));
        approx(
            map_mirror_point((720, 1280), (360.0, 640.0), (0.0, 0.0)).unwrap(),
            (0.0, 0.0),
        );
        approx(
            map_mirror_point((720, 1280), (360.0, 640.0), (360.0, 640.0)).unwrap(),
            (1.0, 1.0),
        );
    }

    #[test]
    fn letterbox_and_pillarbox_bars_are_ignored_and_frame_maps_exactly() {
        // Landscape frame in tall area -> top/bottom letterbox.
        let frame = (1280, 720);
        let area = (360.0, 640.0);
        let (fit_w, fit_h) = aspect_fit_size(frame, area);
        assert!((fit_w - 360.0).abs() < 1e-4);
        let top = (640.0 - fit_h) / 2.0;
        assert!(map_mirror_point(frame, area, (180.0, 0.0)).is_none());
        assert!(map_mirror_point(frame, area, (180.0, 639.0)).is_none());
        approx(
            map_mirror_point(frame, area, (0.0, top)).unwrap(),
            (0.0, 0.0),
        );
        approx(
            map_mirror_point(frame, area, (360.0, top + fit_h)).unwrap(),
            (1.0, 1.0),
        );

        // Portrait frame in wide area -> left/right pillarbox.
        let frame = (720, 1280);
        let area = (640.0, 360.0);
        let (fit_w, _fit_h) = aspect_fit_size(frame, area);
        let left = (640.0 - fit_w) / 2.0;
        assert!(map_mirror_point(frame, area, (0.0, 180.0)).is_none());
        assert!(map_mirror_point(frame, area, (639.0, 180.0)).is_none());
        approx(
            map_mirror_point(frame, area, (left, 0.0)).unwrap(),
            (0.0, 0.0),
        );
        approx(
            map_mirror_point(frame, area, (left + fit_w, 360.0)).unwrap(),
            (1.0, 1.0),
        );
    }

    #[test]
    fn mapping_is_scale_independent_and_clamps_drag_outside_frame() {
        let small = map_mirror_point((720, 1280), (360.0, 640.0), (90.0, 160.0)).unwrap();
        let large = map_mirror_point((720, 1280), (1080.0, 1920.0), (270.0, 480.0)).unwrap();
        approx(small, large);
        approx(
            map_mirror_point_clamped((720, 1280), (360.0, 640.0), (-50.0, 900.0)),
            (0.0, 1.0),
        );
    }

    #[test]
    fn scroll_delta_is_normalized_to_fitted_frame() {
        let scroll =
            scroll_event((720, 1280), (360.0, 640.0), (180.0, 320.0), (36.0, -128.0)).unwrap();
        approx((scroll.x, scroll.y), (0.5, 0.5));
        approx((scroll.dx, scroll.dy), (0.1, -0.2));
        assert!(scroll_event((720, 1280), (640.0, 360.0), (0.0, 180.0), (1.0, 1.0)).is_none());
    }

    #[test]
    fn touch_and_scroll_mapping_follow_rotated_frame_dimensions() {
        let portrait = (720u32, 1280u32);
        let landscape = (1280u32, 720u32);
        let area = (640.0f32, 360.0f32);
        // Landscape video fills the wide area; portrait video pillarboxes.
        approx(
            map_mirror_point(landscape, area, (320.0, 180.0)).unwrap(),
            (0.5, 0.5),
        );
        approx(
            map_mirror_point(portrait, area, (320.0, 180.0)).unwrap(),
            (0.5, 0.5),
        );
        let scroll_landscape =
            scroll_event(landscape, area, (320.0, 180.0), (128.0, -72.0)).unwrap();
        approx((scroll_landscape.dx, scroll_landscape.dy), (0.2, -0.2));
        let scroll_portrait = scroll_event(portrait, area, (320.0, 180.0), (40.5, -72.0)).unwrap();
        approx((scroll_portrait.dx, scroll_portrait.dy), (0.2, -0.2));
    }

    #[test]
    fn input_mapping_matches_rendered_phone_rect_after_window_fit() {
        use crate::video::{
            desired_window_size, rendered_phone_rect, LAYOUT_CHROME_X, LAYOUT_CHROME_Y,
        };
        for (frame, scale) in [
            ((720u32, 1280u32), 1.0f32),
            ((1280, 720), 1.0),
            ((1080, 2400), 2.0),
            ((100, 3000), 1.0),
        ] {
            let window = desired_window_size(frame, scale, Some((1600.0, 1200.0)));
            let screen = (window.0 - LAYOUT_CHROME_X, window.1 - LAYOUT_CHROME_Y);
            let (left, top, w, h) = rendered_phone_rect(frame, scale, screen);
            // Main maps pointer positions through the rendered phone rect; bars are outside it.
            approx(
                map_mirror_point(frame, (w, h), (w / 2.0, h / 2.0)).unwrap(),
                (0.5, 0.5),
            );
            approx(
                map_mirror_point(frame, (w, h), (0.0, 0.0)).unwrap(),
                (0.0, 0.0),
            );
            approx(map_mirror_point(frame, (w, h), (w, h)).unwrap(), (1.0, 1.0));
            if left > 0.0 {
                assert!(map_mirror_point(frame, (w, h), (-0.5, h / 2.0)).is_none());
            }
            if top > 0.0 {
                assert!(map_mirror_point(frame, (w, h), (w / 2.0, -0.5)).is_none());
            }
        }
    }

    #[test]
    fn input_mapping_ignores_bars_when_window_exceeds_native_size() {
        use crate::video::rendered_phone_rect;
        let frame = (1080u32, 2400u32);
        let screen = (800.0f32, 1600.0f32);
        let (left, top, w, h) = rendered_phone_rect(frame, 2.0, screen);
        assert!(left > 0.0 && top > 0.0);
        // Pointer in a bar has negative local coordinates relative to the rendered phone rect.
        assert!(map_mirror_point(frame, (w, h), (-0.5, h / 2.0)).is_none());
        assert!(map_mirror_point(frame, (w, h), (w / 2.0, -10.0)).is_none());
        // Center of the rendered phone maps to normalized device center.
        approx(
            map_mirror_point(frame, (w, h), (w / 2.0, h / 2.0)).unwrap(),
            (0.5, 0.5),
        );
    }

    #[test]
    fn shortcuts_and_special_keys_use_control_modifier_and_android_keycodes() {
        let combo = Modifiers {
            ctrl: true,
            alt: true,
            ..Modifiers::NONE
        };
        assert_eq!(
            shortcut_for(Key::H, &combo),
            Some(Shortcut::Control(ControlEvent::Nav(NavAction::Home)))
        );
        assert_eq!(
            shortcut_for(Key::O, &combo),
            Some(Shortcut::Control(ControlEvent::Rotate(90)))
        );
        assert_eq!(shortcut_for(Key::M, &combo), Some(Shortcut::ToggleMore));
        assert_eq!(
            shortcut_for(Key::ArrowUp, &combo),
            Some(Shortcut::Control(ControlEvent::VolumeUp))
        );
        assert_eq!(
            shortcut_for(Key::Escape, &Modifiers::NONE),
            Some(Shortcut::Control(ControlEvent::Nav(NavAction::Back)))
        );
        assert_eq!(shortcut_for(Key::H, &Modifiers::NONE), None);

        let enter = special_key_event(Key::Enter, true, &combo).unwrap();
        assert_eq!(enter.keycode, 66);
        assert_eq!(enter.action, KeyAction::Down);
        assert_eq!(enter.modifiers, MODIFIER_CTRL | MODIFIER_ALT);
        assert_eq!(
            special_key_event(Key::Backspace, false, &Modifiers::NONE)
                .unwrap()
                .keycode,
            67
        );
        assert_eq!(android_keycode_for_char('a'), 29);
        assert_eq!(android_keycode_for_char('A'), 29);
        assert_eq!(android_keycode_for_char('0'), 7);
        assert_eq!(android_keycode_for_char(' '), 62);
        assert_eq!(android_keycode_for_char('é'), 0);
    }
}
