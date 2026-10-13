// Input event types: Touch, Key, Scroll, Rotate, Rekey, Clipboard.
//
// Variant tags are the bincode declaration index and MUST NOT be renumbered
// (post-G0 no-renumbering rule): Touch, Key, Scroll, Rotate, Rekey = 0..=4 are
// frozen on the wire; Clipboard is appended as 5.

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

/// C3 (Direction B): desktop→device clipboard seed — the desktop's clipboard
/// text pushed into the Android clipboard over the encrypted control channel.
///
/// Payload is the text alone (no timestamp: nothing on either side reads one).
/// Bincode layout: `[4B LE variant=5][8B LE UTF-8 byte length][bytes]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardEvent {
    pub text: String,
}

/// Max clipboard seed in UTF-8 **bytes**, enforced on the desktop before the
/// event is built and on the device before any binder call. 256 KiB is far
/// beyond any real clipboard payload (passwords, codes, snippets) and leaves
/// the ~1 MiB binder transaction `ClipData` rides in with room to spare — so a
/// hostile length can neither OOM the device nor trip
/// `TransactionTooLargeException`.
pub const CLIPBOARD_TEXT_MAX_BYTES: usize = 262_144;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ControlEvent {
    Touch(TouchEvent),
    Key(KeyEvent),
    Scroll(ScrollEvent),
    Rotate(RotateEvent),
    Rekey(RekeyEvent),
    /// C3 (Direction B) — appended, never renumbered against 0..=4.
    Clipboard(ClipboardEvent),
}
