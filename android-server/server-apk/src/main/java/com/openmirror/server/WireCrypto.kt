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

/** Canonical 256-word SAS list (Rust source: `crates/core/src/crypto/sas.rs`). */
private val SAS_WORDLIST = arrayOf(
    "abandon", "ability", "able", "about", "above", "absent", "absorb", "abstract", "absurd", "abuse", "access", "accident",
    "account", "accuse", "achieve", "acid", "acoustic", "acquire", "across", "act", "action", "actor", "actress", "actual",
    "adapt", "add", "addict", "address", "adjust", "admit", "adult", "advance", "advice", "aerobic", "affair", "afford",
    "afraid", "again", "age", "agent", "agree", "ahead", "aim", "air", "airport", "aisle", "alarm", "album",
    "alcohol", "alert", "alien", "all", "alley", "allow", "almost", "alone", "alpha", "already", "also", "alter",
    "always", "amateur", "amazing", "among", "amount", "amused", "analyst", "anchor", "ancient", "anger", "angle", "angry",
    "animal", "ankle", "announce", "annual", "another", "answer", "antenna", "antique", "anxiety", "any", "apart", "apology",
    "appear", "apple", "approve", "april", "arch", "arctic", "area", "arena", "argue", "arm", "armed", "armor",
    "army", "around", "arrange", "arrest", "arrive", "arrow", "art", "artefact", "artist", "artwork", "ask", "aspect",
    "assault", "asset", "assist", "assume", "asthma", "athlete", "atom", "attack", "attend", "attitude", "attract", "auction",
    "audit", "august", "aunt", "author", "auto", "autumn", "average", "avocado", "avoid", "awake", "aware", "awesome",
    "awful", "awkward", "axis", "baby", "bachelor", "bacon", "badge", "bag", "balance", "balcony", "ball", "bamboo",
    "banana", "banner", "bar", "barely", "bargain", "barrel", "base", "basic", "basket", "battle", "beach", "bean",
    "beauty", "because", "become", "beef", "before", "begin", "behave", "behind", "believe", "below", "belt", "bench",
    "benefit", "best", "betray", "better", "between", "beyond", "bicycle", "bid", "bike", "bind", "biology", "bird",
    "birth", "bitter", "black", "blade", "blame", "blanket", "blast", "bleak", "bless", "blind", "blood", "blossom",
    "blow", "blue", "blur", "blush", "board", "boat", "body", "boil", "bomb", "bone", "bonus", "book",
    "boost", "border", "boring", "borrow", "boss", "bottom", "bounce", "box", "boy", "bracket", "brain", "brand",
    "brass", "brave", "bread", "breeze", "brick", "bridge", "brief", "bright", "bring", "brisk", "broccoli", "broken",
    "bronze", "broom", "brother", "brown", "brush", "bubble", "buddy", "budget", "buffalo", "build", "bulb", "bulk",
    "bullet", "bundle", "bunny", "burden", "burger", "burst", "bus", "business", "busy", "butter", "buyer", "buzz",
    "cabbage", "cabin", "cable", "cactus",
)

/**
 * 12-hex SAS bytes from both raw X25519 public keys: SHA-256 over the
 * lexicographically sorted concatenation, first 6 bytes. Order-independent so
 * both peers derive the same value.
 */
internal fun computeSasFingerprint(ourPub: ByteArray, peerPub: ByteArray): String {
    val ourHex = ourPub.joinToString("") { "%02x".format(it) }
    val peerHex = peerPub.joinToString("") { "%02x".format(it) }
    val combined = if (ourHex <= peerHex) ourPub + peerPub else peerPub + ourPub
    return MessageDigest.getInstance("SHA-256").digest(combined).take(6)
        .joinToString("") { "%02x".format(it) }
}

/** Six-word SAS shown to the user (exact parity with Rust `fingerprint_to_sas_string`). */
internal fun computeSasWords(ourPub: ByteArray, peerPub: ByteArray): String {
    val bytes = computeSasFingerprint(ourPub, peerPub).chunked(2).map { it.toInt(16) }
    return bytes.joinToString(" ") { SAS_WORDLIST[it] }
}
