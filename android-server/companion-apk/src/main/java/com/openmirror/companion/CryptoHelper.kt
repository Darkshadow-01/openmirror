package com.openmirror.companion

import android.util.Log
import org.bouncycastle.crypto.generators.X25519KeyPairGenerator
import org.bouncycastle.crypto.params.X25519KeyGenerationParameters
import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.params.X25519PrivateKeyParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.spec.SecretKeySpec
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec

/**
 * E2E encryption helpers for OpenMirror QUIC transport.
 *
 * Matches the Rust crypto stack:
 *   - X25519 key exchange (x25519-dalek)
 *   - HKDF-SHA256 key derivation (ring)
 *   - ChaCha20-Poly1305 encrypt/decrypt (ring)
 *   - SHA-256 fingerprint (ring)
 */
object CryptoHelper {
    private const val TAG = "CryptoHelper"
    const val PUBKEY_LEN = 32
    const val SHARED_SECRET_LEN = 32
    const val ENC_KEY_LEN = 32
    const val NONCE_LEN = 12
    const val TAG_LEN = 16
    const val FINGERPRINT_LEN = 32

    private const val HKDF_SALT = "openmirror-v1"
    private const val HKDF_INFO_D2S = "openmirror-v1-d2s-enc"
    private const val HKDF_INFO_S2D = "openmirror-v1-s2d-enc"
    const val VIDEO_AAD = "openmirror-video"
    const val CONTROL_AAD = "openmirror-control"

    // BIP39-style SAS wordlist (256 words, same as Rust sas.rs)
    private val SAS_WORDLIST = arrayOf(
        "abandon", "ability", "able", "about", "above", "absent", "absorb", "abstract", "absurd",
        "abuse", "access", "accident", "account", "accuse", "achieve", "acid", "acoustic", "acquire",
        "across", "act", "action", "actor", "actress", "actual", "adapt", "add", "addict", "address",
        "adjust", "admit", "adult", "advance", "advice", "aerobic", "affair", "afford", "afraid",
        "again", "age", "agent", "agree", "ahead", "aim", "air", "airport", "aisle", "alarm", "album",
        "alcohol", "alert", "alien", "all", "alley", "allow", "almost", "alone", "alpha", "already",
        "also", "alter", "always", "amateur", "amazing", "among", "amount", "amused", "analyst",
        "anchor", "ancient", "anger", "angle", "angry", "animal", "ankle", "announce", "annual",
        "another", "answer", "antenna", "antique", "anxiety", "any", "apart", "apology", "appear",
        "apple", "approve", "april", "arch", "arctic", "area", "arena", "argue", "arm", "armed",
        "armor", "army", "around", "arrange", "arrest", "arrive", "arrow", "art", "artefact", "artist",
        "artwork", "ask", "aspect", "assault", "asset", "assist", "assume", "asthma", "athlete",
        "atom", "attack", "attend", "attitude", "attract", "auction", "audit", "august", "aunt",
        "author", "auto", "autumn", "average", "avocado", "avoid", "awake", "aware", "awesome",
        "awful", "awkward", "axis", "baby", "bachelor", "bacon", "badge", "bag", "balance", "balcony",
        "ball", "bamboo", "banana", "banner", "bar", "barely", "bargain", "barrel", "base", "basic",
        "basket", "battle", "beach", "bean", "beauty", "because", "become", "beef", "before", "begin",
        "behave", "behind", "believe", "below", "belt", "bench", "benefit", "best", "betray", "better",
        "between", "beyond", "bicycle", "bid", "bike", "bind", "biology", "bird", "birth", "bitter",
        "black", "blade", "blame", "blanket", "blast", "bleak", "bless", "blind", "blood", "blossom",
        "blow", "blue", "blur", "blush", "board", "boat", "body", "boil", "bomb", "bone", "bonus",
        "book", "boost", "border", "boring", "borrow", "boss", "bottom", "bounce", "box", "boy",
        "bracket", "brain", "brand", "brass", "brave", "bread", "breeze", "brick", "bridge", "brief",
        "bright", "bring", "brisk", "broccoli", "broken", "bronze", "broom", "brother", "brown",
        "brush", "bubble", "buddy", "budget", "buffalo", "build", "bulb", "bulk", "bullet", "bundle",
        "bunny", "burden", "burger", "burst", "bus", "business", "busy", "butter", "buyer", "buzz",
        "cabbage", "cabin", "cable", "cactus"
    )

    data class KeyPair(val privateKey: ByteArray, val publicKey: ByteArray) {
        override fun equals(other: Any?): Boolean {
            if (this === other) return true
            if (other !is KeyPair) return false
            return privateKey.contentEquals(other.privateKey) && publicKey.contentEquals(other.publicKey)
        }
        override fun hashCode(): Int = privateKey.contentHashCode() * 31 + publicKey.contentHashCode()
    }

    /**
     * Generate an X25519 keypair.
     */
    fun generateKeyPair(): KeyPair {
        val generator = X25519KeyPairGenerator()
        generator.init(X25519KeyGenerationParameters(SecureRandom()))
        val kp = generator.generateKeyPair()
        val priv = (kp.private as X25519PrivateKeyParameters).encoded
        val pub = (kp.public as X25519PublicKeyParameters).encoded
        return KeyPair(priv, pub)
    }

    /**
     * Compute X25519 ECDH shared secret.
     */
    fun computeSharedSecret(privateKey: ByteArray, theirPublicKey: ByteArray): ByteArray {
        val agreement = X25519Agreement()
        val privParams = X25519PrivateKeyParameters(privateKey, 0)
        agreement.init(privParams)
        val theirPub = X25519PublicKeyParameters(theirPublicKey, 0)
        val secret = ByteArray(SHARED_SECRET_LEN)
        agreement.calculateAgreement(theirPub, secret, 0)
        return secret
    }

    /**
     * Derive session keys via HKDF-SHA256 at epoch 0 (backward-compatible).
     * Returns (d2s_key, s2d_key) — matches Rust derive_session_keys().
     */
    fun deriveSessionKeys(sharedSecret: ByteArray): Pair<ByteArray, ByteArray> {
        return deriveSessionKeysEpoch(sharedSecret, 0)
    }

    /**
     * Derive session keys for a given epoch.
     * Epoch 0 uses original info strings. Epoch N>0 uses epoch-tagged info strings.
     */
    fun deriveSessionKeysEpoch(sharedSecret: ByteArray, epoch: Int): Pair<ByteArray, ByteArray> {
        val prk = hkdfExtract(HKDF_SALT.toByteArray(), sharedSecret)
        val d2sInfo = if (epoch == 0) HKDF_INFO_D2S.toByteArray()
            else "openmirror-v1-d2s-enc-e$epoch".toByteArray()
        val s2dInfo = if (epoch == 0) HKDF_INFO_S2D.toByteArray()
            else "openmirror-v1-s2d-enc-e$epoch".toByteArray()
        val d2s = hkdfExpand(prk, d2sInfo, ENC_KEY_LEN)
        val s2d = hkdfExpand(prk, s2dInfo, ENC_KEY_LEN)
        return Pair(d2s, s2d)
    }

    /**
     * Encrypt with ChaCha20-Poly1305 at epoch 0 (backward-compatible).
     */
    fun encrypt(key: ByteArray, seq: Long, streamId: Int, aad: ByteArray, plaintext: ByteArray): EncryptedData? {
        return encryptEpoch(key, 0, seq, streamId, aad, plaintext)
    }

    /**
     * Encrypt with ChaCha20-Poly1305 at a given epoch.
     */
    fun encryptEpoch(key: ByteArray, epoch: Int, seq: Long, streamId: Int, aad: ByteArray, plaintext: ByteArray): EncryptedData? {
        val nonce = if (epoch == 0) makeNonce(seq, streamId)
            else makeNonceEpoch(epoch, seq, streamId)
        return tryChaCha20Poly1305Javax(key, nonce, aad, plaintext)
            ?: tryBouncyCastleEncrypt(key, nonce, aad, plaintext)
    }

    /**
     * Decrypt with ChaCha20-Poly1305 at epoch 0 (backward-compatible).
     */
    fun decrypt(key: ByteArray, seq: Long, streamId: Int, aad: ByteArray, ciphertext: EncryptedData): ByteArray? {
        return decryptEpoch(key, 0, seq, streamId, aad, ciphertext)
    }

    /**
     * Decrypt with ChaCha20-Poly1305 at a given epoch.
     */
    fun decryptEpoch(key: ByteArray, epoch: Int, seq: Long, streamId: Int, aad: ByteArray, ciphertext: EncryptedData): ByteArray? {
        val nonce = if (epoch == 0) makeNonce(seq, streamId)
            else makeNonceEpoch(epoch, seq, streamId)
        return tryDecryptChaCha20Poly1305Javax(key, nonce, aad, ciphertext)
            ?: tryBouncyCastleDecrypt(key, nonce, aad, ciphertext)
    }

    /**
     * Compute SHA-256 fingerprint of a public key.
     */
    fun computeFingerprint(publicKey: ByteArray): ByteArray {
        val digest = java.security.MessageDigest.getInstance("SHA-256")
        return digest.digest(publicKey)
    }

    /**
     * Compute combined fingerprint of two public keys (order-independent).
     * Matches Rust compute_combined_fingerprint().
     */
    fun computeCombinedFingerprint(pubA: ByteArray, pubB: ByteArray): ByteArray {
        val cmp = pubA.toList().zip(pubB.toList()).firstOrNull { (a, b) -> a != b }?.let { (a, b) -> a - b } ?: 0
        val (first, second) = if (cmp <= 0) Pair(pubA, pubB) else Pair(pubB, pubA)
        val combined = first + second
        val digest = java.security.MessageDigest.getInstance("SHA-256")
        return digest.digest(combined)
    }

    /**
     * Convert fingerprint to 6-word SAS string.
     * Matches Rust fingerprint_to_sas_string().
     */
    fun fingerprintToSas(fingerprint: ByteArray): String {
        return fingerprint.take(6).joinToString(" ") { SAS_WORDLIST[it.toInt() and 0xFF] }
    }

    data class EncryptedData(val data: ByteArray, val tag: ByteArray) {
        override fun equals(other: Any?): Boolean {
            if (this === other) return true
            if (other !is EncryptedData) return false
            return data.contentEquals(other.data) && tag.contentEquals(other.tag)
        }
        override fun hashCode(): Int = data.contentHashCode() * 31 + tag.contentHashCode()
    }

    // --- Internal helpers ---

    private fun makeNonce(seq: Long, streamId: Int): ByteArray {
        val nonce = ByteArray(NONCE_LEN)
        nonce[0] = (seq shr 56).toByte()
        nonce[1] = (seq shr 48).toByte()
        nonce[2] = (seq shr 40).toByte()
        nonce[3] = (seq shr 32).toByte()
        nonce[4] = (seq shr 24).toByte()
        nonce[5] = (seq shr 16).toByte()
        nonce[6] = (seq shr 8).toByte()
        nonce[7] = seq.toByte()
        nonce[8] = (streamId shr 24).toByte()
        nonce[9] = (streamId shr 16).toByte()
        nonce[10] = (streamId shr 8).toByte()
        nonce[11] = streamId.toByte()
        return nonce
    }

    private fun makeNonceEpoch(epoch: Int, seq: Long, streamId: Int): ByteArray {
        val nonce = ByteArray(NONCE_LEN)
        nonce[0] = (epoch shr 24).toByte()
        nonce[1] = (epoch shr 16).toByte()
        nonce[2] = (epoch shr 8).toByte()
        nonce[3] = epoch.toByte()
        nonce[4] = (streamId shr 24).toByte()
        nonce[5] = (streamId shr 16).toByte()
        nonce[6] = (streamId shr 8).toByte()
        nonce[7] = streamId.toByte()
        nonce[8] = (seq shr 24).toByte()
        nonce[9] = (seq shr 16).toByte()
        nonce[10] = (seq shr 8).toByte()
        nonce[11] = seq.toByte()
        return nonce
    }

    // HKDF-SHA256 extract
    private fun hkdfExtract(salt: ByteArray, ikm: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(salt, "HmacSHA256"))
        return mac.doFinal(ikm)
    }

    // HKDF-SHA256 expand
    private fun hkdfExpand(prk: ByteArray, info: ByteArray, length: Int): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(prk, "HmacSHA256"))
        val result = ByteArray(length)
        var counter = 1
        var offset = 0
        var previous = ByteArray(0)
        while (offset < length) {
            val input = previous + info + counter.toByte()
            previous = mac.doFinal(input)
            val copyLen = minOf(previous.size, length - offset)
            System.arraycopy(previous, 0, result, offset, copyLen)
            offset += copyLen
            counter++
        }
        return result
    }

    // Try javax.crypto ChaCha20-Poly1305 (Android API 28+)
    private fun tryChaCha20Poly1305Javax(
        key: ByteArray, nonce: ByteArray, aad: ByteArray, plaintext: ByteArray
    ): EncryptedData? {
        return try {
            val cipher = Cipher.getInstance("ChaCha20-Poly1305")
            val keySpec = SecretKeySpec(key, "ChaCha20")
            val ivSpec = IvParameterSpec(nonce)
            cipher.init(Cipher.ENCRYPT_MODE, keySpec, ivSpec)
            cipher.updateAAD(aad)
            val output = cipher.doFinal(plaintext)
            // javax.crypto appends 16-byte tag
            val data = output.copyOf(output.size - TAG_LEN)
            val tag = output.copyOfRange(output.size - TAG_LEN, output.size)
            EncryptedData(data, tag)
        } catch (e: Exception) {
            null
        }
    }

    private fun tryDecryptChaCha20Poly1305Javax(
        key: ByteArray, nonce: ByteArray, aad: ByteArray, ciphertext: EncryptedData
    ): ByteArray? {
        return try {
            val cipher = Cipher.getInstance("ChaCha20-Poly1305")
            val keySpec = SecretKeySpec(key, "ChaCha20")
            val ivSpec = IvParameterSpec(nonce)
            cipher.init(Cipher.DECRYPT_MODE, keySpec, ivSpec)
            cipher.updateAAD(aad)
            // Reconstruct: ciphertext + tag
            val input = ciphertext.data + ciphertext.tag
            cipher.doFinal(input)
        } catch (e: Exception) {
            null
        }
    }

    /**
     * BouncyCastle fallback for ChaCha20-Poly1305 — the only path on API 26–27
     * (`javax.crypto` ChaCha20-Poly1305 is API 28+).
     *
     * Standard BC AEAD usage (org.bouncycastle.crypto.modes.ChaCha20Poly1305):
     * processBytes emits output in 64-byte blocks and buffers the tail, so
     * plaintext tail AND the 16-byte tag both come out of processBytes +
     * doFinal into one buffer of `plaintext.size + TAG_LEN`. (The old code
     * sent the tail into a standalone 16-byte tag buffer, which made doFinal
     * throw OutputLengthException for every plaintext that wasn't a 64-byte
     * multiple — i.e. almost every frame on API 26–27.)
     */
    internal fun tryBouncyCastleEncrypt(
        key: ByteArray, nonce: ByteArray, aad: ByteArray, plaintext: ByteArray
    ): EncryptedData? {
        return try {
            val engine = org.bouncycastle.crypto.modes.ChaCha20Poly1305()
            engine.init(true, org.bouncycastle.crypto.params.ParametersWithIV(
                org.bouncycastle.crypto.params.KeyParameter(key), nonce
            ))
            if (aad.isNotEmpty()) {
                engine.processAADBytes(aad, 0, aad.size)
            }
            val out = ByteArray(plaintext.size + TAG_LEN)
            var written = engine.processBytes(plaintext, 0, plaintext.size, out, 0)
            written += engine.doFinal(out, written)
            EncryptedData(
                out.copyOfRange(0, written - TAG_LEN),
                out.copyOfRange(written - TAG_LEN, written)
            )
        } catch (e: Exception) {
            Log.e(TAG, "BouncyCastle encrypt failed: ${e.message}")
            null
        }
    }

    /**
     * BouncyCastle fallback decrypt — standard BC AEAD usage: feed
     * ciphertext||tag through processBytes, then doFinal, which verifies the
     * Poly1305 tag in constant time and throws InvalidCipherTextException on
     * any mismatch (surfaced here as null).
     *
     * F5: the old code appended a stray `processAADByte(0)` after the
     * ciphertext and compared against a manual Poly1305 MAC keyed with the
     * RAW ChaCha20 key instead of the one-time key ChaCha20 derives from
     * counter 0 (RFC 8439 §2.6) — honest tags could never match, so every
     * BC-path decrypt failed closed and API 26–27 devices could never
     * complete a session.
     */
    internal fun tryBouncyCastleDecrypt(
        key: ByteArray, nonce: ByteArray, aad: ByteArray, ciphertext: EncryptedData
    ): ByteArray? {
        return try {
            val engine = org.bouncycastle.crypto.modes.ChaCha20Poly1305()
            engine.init(false, org.bouncycastle.crypto.params.ParametersWithIV(
                org.bouncycastle.crypto.params.KeyParameter(key), nonce
            ))
            if (aad.isNotEmpty()) {
                engine.processAADBytes(aad, 0, aad.size)
            }
            val input = ciphertext.data + ciphertext.tag
            val out = ByteArray(input.size) // plaintext is input.size - TAG_LEN
            var written = engine.processBytes(input, 0, input.size, out, 0)
            written += engine.doFinal(out, written) // throws on tag mismatch
            out.copyOf(written)
        } catch (e: Exception) {
            Log.e(TAG, "BouncyCastle decrypt failed: ${e.message}")
            null
        }
    }
}
