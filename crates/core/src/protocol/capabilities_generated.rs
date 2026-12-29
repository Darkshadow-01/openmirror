// @generated from protocol/v0/capabilities.json — do not edit.
// Regenerate with: cargo test -p openmirror-core --test capability_registry \
//   --features test-utils generate_capability_constants

pub const PROTOCOL_VERSION: u16 = 2;
pub const MIN_SUPPORTED_PROTOCOL_VERSION: u16 = 1;
pub const CAPABILITY_VIDEO: u32 = 1 << 0;
pub const CAPABILITY_AUDIO: u32 = 1 << 1;
pub const CAPABILITY_CONTROL: u32 = 1 << 2;
pub const CAPABILITY_CLIPBOARD: u32 = 1 << 3;
pub const CAPABILITY_NOTIFICATIONS: u32 = 1 << 4;
pub const CAPABILITY_FILE_TRANSFER: u32 = 1 << 5;
pub const KNOWN_CAPABILITIES: u32 = CAPABILITY_VIDEO
    | CAPABILITY_AUDIO
    | CAPABILITY_CONTROL
    | CAPABILITY_CLIPBOARD
    | CAPABILITY_NOTIFICATIONS
    | CAPABILITY_FILE_TRANSFER;
