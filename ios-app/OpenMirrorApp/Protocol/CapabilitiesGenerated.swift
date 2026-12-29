// @generated from protocol/v0/capabilities.json — do not edit.
// Regenerate with: cargo test -p openmirror-core --test capability_registry \
//   --features test-utils generate_capability_constants

import Foundation

enum WireCapabilities {
    static let PROTOCOL_VERSION: UInt16 = 2
    static let MIN_SUPPORTED_PROTOCOL_VERSION: UInt16 = 1
    static let CAPABILITY_VIDEO: UInt32 = 1 << 0
    static let CAPABILITY_AUDIO: UInt32 = 1 << 1
    static let CAPABILITY_CONTROL: UInt32 = 1 << 2
    static let CAPABILITY_CLIPBOARD: UInt32 = 1 << 3
    static let CAPABILITY_NOTIFICATIONS: UInt32 = 1 << 4
    static let CAPABILITY_FILE_TRANSFER: UInt32 = 1 << 5
    static let KNOWN_CAPABILITIES: UInt32 = CAPABILITY_VIDEO | CAPABILITY_AUDIO | CAPABILITY_CONTROL | CAPABILITY_CLIPBOARD | CAPABILITY_NOTIFICATIONS | CAPABILITY_FILE_TRANSFER
}
