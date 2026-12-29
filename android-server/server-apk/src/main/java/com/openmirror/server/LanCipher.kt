package com.openmirror.server

import java.nio.ByteBuffer
import java.nio.ByteOrder
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Phase 2e LAN payload AEAD + frame envelope.
 *
 * Plaintext never crosses a QUIC stream: each payload is sealed with the
 * X25519/HKDF channel key (s2d for device→desktop, d2s for desktop→device)
 * using the existing wire nonce [buildWireNonce] and a per-channel AAD. The
 * envelope is byte-compatible with [parseControlWire] so one parser serves
 * both USB and LAN frames.
 *
 * The AAD string is Android-local until the Rust QUIC peer adopts the same
 * constant — pinned in docs/PHASE_2_LAN_PROTOCOL.md §3.2.
 *
 * Pure JVM (JCA ChaCha20-Poly1305) so the round trip is unit-tested.
 */
internal const val LAN_PROTOCOL_ALPN: String = "openmirror/2"

internal fun lanAad(channel: Int): ByteArray =
    "openmirror-lan-v1:$channel".toByteArray(Charsets.UTF_8)

/** Seal [plaintext]; returns ciphertext||16B tag, or null on invalid input. */
internal fun sealLanPayload(
    key: ByteArray,
    epoch: Int,
    seq: Long,
    channel: Int,
    plaintext: ByteArray,
): ByteArray? {
    if (key.size != 32 || !LanChannel.isValid(channel)) return null
    return try {
        val cipher = Cipher.getInstance("ChaCha20-Poly1305")
        cipher.init(
            Cipher.ENCRYPT_MODE,
            SecretKeySpec(key, "ChaCha20-Poly1305"),
            IvParameterSpec(buildWireNonce(epoch, seq, channel)),
        )
        cipher.updateAAD(lanAad(channel))
        cipher.doFinal(plaintext)
    } catch (_: Exception) {
        null
    }
}

/** Open ciphertext||16B tag; null on any authentication/format failure. */
internal fun openLanPayload(
    key: ByteArray,
    epoch: Int,
    seq: Long,
    channel: Int,
    sealed: ByteArray,
): ByteArray? {
    if (key.size != 32 || !LanChannel.isValid(channel) || sealed.size < 16) return null
    return try {
        val cipher = Cipher.getInstance("ChaCha20-Poly1305")
        cipher.init(
            Cipher.DECRYPT_MODE,
            SecretKeySpec(key, "ChaCha20-Poly1305"),
            IvParameterSpec(buildWireNonce(epoch, seq, channel)),
        )
        cipher.updateAAD(lanAad(channel))
        cipher.doFinal(sealed)
    } catch (_: Exception) {
        null
    }
}

/**
 * Build the envelope body (no outer 4B length prefix — [writeLanFrame] adds
 * that). Identical to Rust `build_control_frame` layout with ct-only length.
 */
internal fun buildLanFrame(
    frameType: Int,
    epoch: Int,
    seq: Long,
    channel: Int,
    sealed: ByteArray,
): ByteArray? {
    if (sealed.size < 16 || !LanChannel.isValid(channel)) return null
    val cipherLen = sealed.size - 16
    return ByteBuffer.allocate(24 + sealed.size)
        .order(ByteOrder.LITTLE_ENDIAN)
        .putInt(frameType)
        .putInt(epoch)
        .putLong(seq)
        .putInt(channel)
        .putInt(cipherLen)
        .put(sealed)
        .array()
}
