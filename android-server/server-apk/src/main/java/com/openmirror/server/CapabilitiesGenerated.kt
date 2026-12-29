// @generated from protocol/v0/capabilities.json — do not edit.
// Regenerate with: cargo test -p openmirror-core --test capability_registry \
//   --features test-utils generate_capability_constants

package com.openmirror.server

internal const val PROTOCOL_VERSION: Int = 2
internal const val MIN_SUPPORTED_PROTOCOL_VERSION: Int = 1
internal const val CAPABILITY_VIDEO: Int = 1 shl 0
internal const val CAPABILITY_AUDIO: Int = 1 shl 1
internal const val CAPABILITY_CONTROL: Int = 1 shl 2
internal const val CAPABILITY_CLIPBOARD: Int = 1 shl 3
internal const val CAPABILITY_NOTIFICATIONS: Int = 1 shl 4
internal const val CAPABILITY_FILE_TRANSFER: Int = 1 shl 5
internal const val KNOWN_CAPABILITIES: Int = CAPABILITY_VIDEO or CAPABILITY_AUDIO or CAPABILITY_CONTROL or CAPABILITY_CLIPBOARD or CAPABILITY_NOTIFICATIONS or CAPABILITY_FILE_TRANSFER
