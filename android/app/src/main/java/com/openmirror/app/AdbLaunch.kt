package com.openmirror.app

/** Parsed `am start` extras used by the Host's ADB Link fallback. */
object AdbLaunch {
    const val EXTRA_PORT = "openmirror.adb.port"
    const val EXTRA_PAIRING_PAYLOAD = "openmirror.pairing_payload"
    const val LOOPBACK = "127.0.0.1"

    data class Request(val port: Int, val pairingPayload: String?)

    fun parse(portValue: String?, pairingPayload: String?): Request? {
        val port = portValue?.trim()?.toIntOrNull() ?: return null
        if (port !in 1..65535) return null
        return Request(port, pairingPayload?.takeIf { it.isNotEmpty() })
    }
}
