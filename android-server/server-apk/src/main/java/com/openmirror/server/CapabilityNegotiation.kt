package com.openmirror.server

/**
 * Phase 2e capability/version negotiation (Rust source of truth:
 * `protocol::continuity::negotiate_capabilities`). The intersection is taken
 * only after both messages pass the same validation as their codecs.
 */

/** Capabilities the Android agent can offer on a given SDK level. */
internal fun androidCapabilities(
    sdkInt: Int,
    videoSupported: Boolean = true,
    controlSupported: Boolean = true,
): Int =
    (if (videoSupported) CAPABILITY_VIDEO else 0) or
        (if (controlSupported) CAPABILITY_CONTROL else 0) or
        CAPABILITY_CLIPBOARD or
        CAPABILITY_NOTIFICATIONS or
        CAPABILITY_FILE_TRANSFER or
        (if (sdkInt >= 29) CAPABILITY_AUDIO else 0)

/** Local advertisement used by the handshake stream, masked by per-device switches. */
internal fun androidCapabilityNegotiation(
    displayName: String,
    sdkInt: Int,
    permissions: Int = KNOWN_CAPABILITIES,
    videoSupported: Boolean = true,
    controlSupported: Boolean = true,
): CapabilityNegotiation? =
    CapabilityNegotiation(
        PROTOCOL_VERSION,
        androidCapabilities(sdkInt, videoSupported, controlSupported) and
            permissions and KNOWN_CAPABILITIES,
        displayName,
    ).takeIf { validCapabilityNegotiation(it) }

/**
 * Intersect the two peers' capability masks after validating both messages.
 * Returns null when either side is invalid (unknown bits, version out of
 * range, non-displayable name) — fail closed, never a partial session.
 */
internal fun negotiateCapabilities(
    local: CapabilityNegotiation,
    remote: CapabilityNegotiation,
): Int? {
    if (!validCapabilityNegotiation(local) || !validCapabilityNegotiation(remote)) return null
    return local.capabilities and remote.capabilities and KNOWN_CAPABILITIES
}

internal fun validCapabilityNegotiation(n: CapabilityNegotiation): Boolean =
    n.protocolVersion in MIN_SUPPORTED_PROTOCOL_VERSION..PROTOCOL_VERSION &&
        (n.capabilities and KNOWN_CAPABILITIES.inv()) == 0 &&
        validateDisplayName(n.displayName)
