package com.openmirror.server

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.util.Base64
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * QR-code LAN pairing URI + HMAC proof mirror (Rust source of truth:
 * `crates/core/src/discovery/qr_pairing.rs`, PRD F3.8).
 *
 * URI: `openmirror://pair?v=1&host=<host>&port=<port>&pk=<b64url>&secret=<b64url>&exp=<unix-ms>`.
 * Proof: `HMAC-SHA256(secret, "openmirror-qr-pair-v1" || desktop_pub || device_pub || exp_le64)`.
 * Strict parsing matches Rust: exactly six known unique fields, canonical
 * unpadded base64url, 32-byte desktop key, 16-byte secret, valid host/port/expiry.
 */
internal const val QR_PAIRING_URI_PREFIX: String = "openmirror://pair?"
internal const val QR_PAIRING_URI_VERSION: Int = 1
internal const val QR_PAIRING_SECRET_BYTES: Int = 16
internal const val QR_PAIRING_PROOF_VERSION: Int = 1
internal const val QR_PAIRING_PROOF_BYTES: Int = 33
internal const val QR_PAIRING_ACK_BYTES: Int = 1
internal const val QR_PAIRING_DEFAULT_TTL_MS: Long = 120_000
internal const val QR_PAIRING_MAX_TTL_MS: Long = 600_000
internal const val QR_PAIRING_MAX_FAILED_ATTEMPTS: Int = 5
private const val QR_PAIRING_MAX_HOST_BYTES: Int = 255
private const val QR_PAIRING_PROOF_DOMAIN: String = "openmirror-qr-pair-v1"

internal data class QrPairingOffer(
    val desktopPublic: ByteArray,
    val host: String,
    val port: Int,
    val secret: ByteArray,
    val expiresAtMs: Long,
) {
    fun isExpired(nowMs: Long): Boolean = nowMs >= expiresAtMs

    /** Canonical URI matching Rust `QrPairingOffer::encode_uri`. */
    fun encodeUri(): String {
        val b64 = Base64.getUrlEncoder().withoutPadding()
        return "$QR_PAIRING_URI_PREFIX" +
            "v=$QR_PAIRING_URI_VERSION" +
            "&host=$host" +
            "&port=$port" +
            "&pk=${b64.encodeToString(desktopPublic)}" +
            "&secret=${b64.encodeToString(secret)}" +
            "&exp=$expiresAtMs"
    }

    /** Stream-0 proof payload `[1B version=1][32B HMAC-SHA256]`. */
    fun proofFor(devicePublic: ByteArray): ByteArray? {
        val mac = pairingHmac(secret, desktopPublic, devicePublic, expiresAtMs) ?: return null
        return ByteArray(QR_PAIRING_PROOF_BYTES).also {
            it[0] = QR_PAIRING_PROOF_VERSION.toByte()
            System.arraycopy(mac, 0, it, 1, mac.size)
        }
    }

    companion object {
        fun parseUri(uri: String): QrPairingOffer? {
            if (!uri.startsWith(QR_PAIRING_URI_PREFIX)) return null
            val body = uri.substring(QR_PAIRING_URI_PREFIX.length)
            val parts = body.split('&')
            if (parts.size != 6) return null
            val fields = HashMap<String, String>(8)
            for (part in parts) {
                val eq = part.indexOf('=')
                if (eq <= 0) return null
                val key = part.substring(0, eq)
                val value = part.substring(eq + 1)
                if (key !in QUERY_KEYS) return null
                if (fields.put(key, value) != null) return null
            }
            val version = fields["v"]?.toIntOrNull() ?: return null
            if (version != QR_PAIRING_URI_VERSION) return null
            val host = fields["host"] ?: return null
            if (!isValidHost(host)) return null
            val port = fields["port"]?.toIntOrNull() ?: return null
            if (port !in 1..65_535) return null
            val desktopPublic = decodeBase64Url(fields["pk"] ?: return null) ?: return null
            if (desktopPublic.size != 32) return null
            val secret = decodeBase64Url(fields["secret"] ?: return null) ?: return null
            if (secret.size != QR_PAIRING_SECRET_BYTES) return null
            val expiresAtMs = fields["exp"]?.toLongOrNull() ?: return null
            if (expiresAtMs <= 0L) return null
            return QrPairingOffer(desktopPublic, host, port, secret, expiresAtMs)
        }

        private val QUERY_KEYS = setOf("v", "host", "port", "pk", "secret", "exp")

        private fun isValidHost(host: String): Boolean {
            val bytes = host.toByteArray(Charsets.UTF_8)
            if (bytes.isEmpty() || bytes.size > QR_PAIRING_MAX_HOST_BYTES) return false
            return host.none { c ->
                c.isISOControl() || c.isWhitespace() || c in "/\\?#&=%"
            }
        }

        /** Strict unpadded canonical base64url, matching Rust URL_SAFE_NO_PAD. */
        private fun decodeBase64Url(value: String): ByteArray? {
            if (value.isEmpty() || value.indexOf('=') >= 0) return null
            val decoded = try {
                Base64.getUrlDecoder().decode(value)
            } catch (_: IllegalArgumentException) {
                return null
            }
            val canonical = Base64.getUrlEncoder().withoutPadding().encodeToString(decoded)
            return if (canonical == value) decoded else null
        }
    }
}

internal fun pairingHmac(
    secret: ByteArray,
    desktopPublic: ByteArray,
    devicePublic: ByteArray,
    expiresAtMs: Long,
): ByteArray? {
    if (secret.size != QR_PAIRING_SECRET_BYTES) return null
    if (desktopPublic.size != 32 || devicePublic.size != 32) return null
    val message = ByteBuffer.allocate(
        QR_PAIRING_PROOF_DOMAIN.length + 32 + 32 + 8
    ).order(ByteOrder.LITTLE_ENDIAN)
        .put(QR_PAIRING_PROOF_DOMAIN.toByteArray(Charsets.US_ASCII))
        .put(desktopPublic)
        .put(devicePublic)
        .putLong(expiresAtMs)
        .array()
    return try {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(secret, "HmacSHA256"))
        mac.doFinal(message)
    } catch (_: Exception) {
        null
    }
}

internal fun pairingAckPayload(): ByteArray = byteArrayOf(QR_PAIRING_PROOF_VERSION.toByte())

internal fun pairingAckValid(payload: ByteArray): Boolean =
    payload.size == QR_PAIRING_ACK_BYTES && payload[0].toInt() == QR_PAIRING_PROOF_VERSION

internal fun verifyPairingProofMac(
    offer: QrPairingOffer,
    devicePublic: ByteArray,
    proof: ByteArray,
): Boolean {
    if (proof.size != QR_PAIRING_PROOF_BYTES) return false
    if (proof[0].toInt() != QR_PAIRING_PROOF_VERSION) return false
    val expected = pairingHmac(offer.secret, offer.desktopPublic, devicePublic, offer.expiresAtMs)
        ?: return false
    return MessageDigest.isEqual(expected, proof.copyOfRange(1, proof.size))
}
