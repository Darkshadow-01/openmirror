package com.openmirror.server

import java.security.MessageDigest
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * Shared USB/LAN crypto helpers (Rust source of truth:
 * `crates/core/src/crypto/{hkdf,session}.rs`). Extracted from SocketServer so
 * the QUIC LAN server derives keys and the SAS fingerprint byte-identically
 * instead of carrying a second copy.
 *
 * Pure JVM (no Android APIs) so plain JUnit can pin it against
 * crypto-vectors.json.
 */

/** HKDF-SHA256 (single-block expand), identical to Rust `derive_session_keys`. */
internal fun hkdfSha256(salt: ByteArray, ikm: ByteArray, info: ByteArray, length: Int): ByteArray {
    val extractMac = Mac.getInstance("HmacSHA256")
    extractMac.init(SecretKeySpec(salt, "HmacSHA256"))
    val prk = extractMac.doFinal(ikm)

    val expandMac = Mac.getInstance("HmacSHA256")
    expandMac.init(SecretKeySpec(prk, "HmacSHA256"))
    expandMac.update(info)
    expandMac.update(byteArrayOf(0x01))
    return expandMac.doFinal().copyOf(length)
}

/**
 * 12-hex SAS from both raw X25519 public keys: SHA-256 over the
 * lexicographically sorted concatenation, first 6 bytes. Order-independent so
 * both peers display the same code.
 */
internal fun computeSasFingerprint(ourPub: ByteArray, peerPub: ByteArray): String {
    val ourHex = ourPub.joinToString("") { "%02x".format(it) }
    val peerHex = peerPub.joinToString("") { "%02x".format(it) }
    val combined = if (ourHex <= peerHex) ourPub + peerPub else peerPub + ourPub
    return MessageDigest.getInstance("SHA-256").digest(combined).take(6)
        .joinToString("") { "%02x".format(it) }
}
