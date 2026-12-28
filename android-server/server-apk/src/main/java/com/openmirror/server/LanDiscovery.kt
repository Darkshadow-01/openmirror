package com.openmirror.server

import java.security.MessageDigest

/**
 * Phase 2e LAN discovery contract (PHASE_2 §1): advertise
 * `_openmirror._tcp` on port 7200 with TXT `v`, `plat`, `fp`, `caps`.
 *
 * Pure JVM — [MdnsAdvertiser] is the Android NsdManager adapter and this file
 * holds only the TXT contract, so plain JUnit pins it without a device.
 *
 * `fp` is a 16-hex-character truncated SHA-256 fingerprint. It is a discovery
 * hint only; authentication still happens through the X25519 handshake + SAS.
 */
internal const val LAN_PORT: Int = 7200
internal const val MDNS_SERVICE_TYPE: String = "_openmirror._tcp."
internal const val MDNS_SERVICE_NAME: String = "OpenMirror"
internal const val DISCOVERY_FINGERPRINT_HEX_LEN: Int = 16
internal const val DISCOVERY_PLATFORM_ANDROID: String = "android"
internal const val DISCOVERY_PLATFORM_IOS: String = "ios"

internal data class LanAdvertisement(
    val fingerprintHex: String,
    val capabilities: Int,
    val platform: String = DISCOVERY_PLATFORM_ANDROID,
    val port: Int = LAN_PORT,
)

/** LAN is opt-in: only an explicit enable flag or pairing URI starts it. */
internal fun lanExposureEnabled(enableLan: Boolean, pairingUri: String?): Boolean =
    enableLan || !pairingUri.isNullOrBlank()

private val CAPABILITY_TXT_NAMES: List<Pair<String, Int>> = listOf(
    "video" to CAPABILITY_VIDEO,
    "audio" to CAPABILITY_AUDIO,
    "control" to CAPABILITY_CONTROL,
    "clip" to CAPABILITY_CLIPBOARD,
    "notif" to CAPABILITY_NOTIFICATIONS,
    "file" to CAPABILITY_FILE_TRANSFER,
)

/** Capability mask → `caps` TXT value (`video,audio,...`), unknown bits ignored. */
internal fun capabilityTxt(capabilities: Int): String =
    CAPABILITY_TXT_NAMES.filter { capabilities and it.second != 0 }.joinToString(",") { it.first }

/** Strict `caps` TXT parse: unknown names reject (same fail-closed rule as the wire mask). */
internal fun parseCapabilityTxt(csv: String): Int? {
    if (csv.isEmpty()) return 0
    var mask = 0
    for (name in csv.split(',')) {
        val bit = CAPABILITY_TXT_NAMES.firstOrNull { it.first == name }?.second ?: return null
        mask = mask or bit
    }
    return mask
}

internal fun isDiscoveryFingerprint(hex: String): Boolean =
    hex.length == DISCOVERY_FINGERPRINT_HEX_LEN && hex.all { it in '0'..'9' || it in 'a'..'f' }

/** Truncated SHA-256 hex fingerprint of the device's X25519 public key. */
internal fun discoveryFingerprint(publicKey: ByteArray): String {
    require(publicKey.isNotEmpty()) { "identity public key must not be empty" }
    return MessageDigest.getInstance("SHA-256").digest(publicKey)
        .take(DISCOVERY_FINGERPRINT_HEX_LEN / 2)
        .joinToString("") { "%02x".format(it) }
}

/** Build the TXT record map, or null when the advertisement is invalid. */
internal fun lanTxtRecords(ad: LanAdvertisement): Map<String, String>? {
    if (!isDiscoveryFingerprint(ad.fingerprintHex)) return null
    if (ad.port !in 1..65535) return null
    if ((ad.capabilities and KNOWN_CAPABILITIES.inv()) != 0) return null
    if (ad.platform != DISCOVERY_PLATFORM_ANDROID && ad.platform != DISCOVERY_PLATFORM_IOS) return null
    return mapOf(
        "v" to PROTOCOL_VERSION.toString(),
        "plat" to ad.platform,
        "fp" to ad.fingerprintHex,
        "caps" to capabilityTxt(ad.capabilities),
    )
}

/** Parse a discovered peer's TXT records; null on any unknown/invalid value. */
internal fun parseLanTxt(records: Map<String, String>): LanAdvertisement? {
    val version = records["v"]?.toIntOrNull() ?: return null
    if (version !in MIN_SUPPORTED_PROTOCOL_VERSION..PROTOCOL_VERSION) return null
    val platform = records["plat"] ?: return null
    if (platform != DISCOVERY_PLATFORM_ANDROID && platform != DISCOVERY_PLATFORM_IOS) return null
    val fingerprint = records["fp"]?.lowercase() ?: return null
    if (!isDiscoveryFingerprint(fingerprint)) return null
    val capabilities = parseCapabilityTxt(records["caps"] ?: return null) ?: return null
    return LanAdvertisement(fingerprint, capabilities, platform)
}
