// Input event types: Touch, Key, Scroll, Rotate, Rekey.
// Variant tags are the bincode declaration index and MUST NOT be renumbered
// (post-G0 no-renumbering rule): 0..=4 are frozen on the wire.

use serde::{Deserialize, Serialize};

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ControlEvent {
    Touch(TouchEvent),
    Key(KeyEvent),
    Scroll(ScrollEvent),
    Rotate(RotateEvent),
    Rekey(RekeyEvent),
}
