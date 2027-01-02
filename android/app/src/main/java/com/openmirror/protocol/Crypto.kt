package com.openmirror.protocol

import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.digests.SHA256Digest
import org.bouncycastle.crypto.generators.HKDFBytesGenerator
import org.bouncycastle.crypto.modes.ChaCha20Poly1305
import org.bouncycastle.crypto.params.AEADParameters
import org.bouncycastle.crypto.params.HKDFParameters
import org.bouncycastle.crypto.params.KeyParameter
import org.bouncycastle.crypto.params.X25519PrivateKeyParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import java.security.MessageDigest
import java.security.SecureRandom

const val PUBLIC_KEY_LEN = 32
const val PRIVATE_KEY_LEN = 32
const val ENC_KEY_LEN = 32
const val NONCE_LEN = 12
const val TAG_LEN = 16
const val FINGERPRINT_LEN = 32

class PublicKey(bytes: ByteArray) {
    val bytes: ByteArray = bytes.copyOf()

    init {
        if (bytes.size != PUBLIC_KEY_LEN) {
            throw ProtocolException("invalid public key length: ${bytes.size}")
        }
    }

    override fun equals(other: Any?): Boolean =
        other is PublicKey && bytes.contentEquals(other.bytes)

    override fun hashCode(): Int = bytes.contentHashCode()

    override fun toString(): String = "PublicKey(${b64UrlEncode(bytes)})"
}

class KeyPair private constructor(
    private val privateKey: ByteArray,
    val public: PublicKey,
) {
    fun privateBytes(): ByteArray = privateKey.copyOf()

    fun sharedSecret(peer: PublicKey): ByteArray = computeSharedSecret(privateKey, peer)

    companion object {
        fun generate(): KeyPair {
            val privateParams = X25519PrivateKeyParameters(SecureRandom())
            return fromPrivateBytes(privateParams.encoded)
        }

        fun fromPrivateBytes(bytes: ByteArray): KeyPair {
            if (bytes.size != PRIVATE_KEY_LEN) {
                throw ProtocolException("invalid private key length: ${bytes.size}")
            }
            val privateParams = X25519PrivateKeyParameters(bytes.copyOf(), 0)
            val publicParams = privateParams.generatePublicKey()
            return KeyPair(privateParams.encoded, PublicKey(publicParams.encoded))
        }
    }
}

fun computeSharedSecret(ourPrivate: ByteArray, theirPublic: PublicKey): ByteArray {
    if (ourPrivate.size != PRIVATE_KEY_LEN) {
        throw ProtocolException("invalid private key length: ${ourPrivate.size}")
    }
    return try {
        val agreement = X25519Agreement()
        agreement.init(X25519PrivateKeyParameters(ourPrivate.copyOf(), 0))
        val out = ByteArray(PUBLIC_KEY_LEN)
        agreement.calculateAgreement(X25519PublicKeyParameters(theirPublic.bytes, 0), out, 0)
        if (out.all { it == 0.toByte() }) {
            throw ProtocolException("key agreement failed")
        }
        out
    } catch (e: ProtocolException) {
        throw e
    } catch (e: Exception) {
        throw ProtocolException("key agreement failed", e)
    }
}

class EncryptionKey(bytes: ByteArray) {
    val bytes: ByteArray = bytes.copyOf()

    init {
        if (bytes.size != ENC_KEY_LEN) {
            throw ProtocolException("invalid key length: ${bytes.size}")
        }
    }

    override fun equals(other: Any?): Boolean =
        other is EncryptionKey && bytes.contentEquals(other.bytes)

    override fun hashCode(): Int = bytes.contentHashCode()
}

object Nonce {
    fun fromSeqAndStream(seq: ULong, streamId: Int): ByteArray {
        val out = ByteArray(NONCE_LEN)
        for (i in 0 until 8) {
            out[7 - i] = ((seq shr (i * 8)) and 0xFFuL).toByte()
        }
        for (i in 0 until 4) {
            out[8 + i] = (streamId ushr ((3 - i) * 8)).toByte()
        }
        return out
    }

    fun fromEpochSeqStream(epoch: Int, seq: ULong, streamId: Int): ByteArray {
        if (seq > 0xFFFF_FFFFuL) {
            throw ProtocolException("sequence exceeds nonce space")
        }
        val out = ByteArray(NONCE_LEN)
        val seqLow = seq.toUInt()
        for (i in 0 until 4) {
            out[i] = (epoch ushr ((3 - i) * 8)).toByte()
            out[4 + i] = (streamId ushr ((3 - i) * 8)).toByte()
            out[8 + i] = (seqLow shr ((3 - i) * 8)).toByte()
        }
        return out
    }
}

fun deriveSessionKeys(sharedSecret: ByteArray): Pair<EncryptionKey, EncryptionKey> =
    deriveSessionKeysEpoch(sharedSecret, 0)

fun deriveSessionKeysEpoch(sharedSecret: ByteArray, epoch: Int): Pair<EncryptionKey, EncryptionKey> {
    if (sharedSecret.size != 32) {
        throw ProtocolException("invalid shared secret length: ${sharedSecret.size}")
    }
    val d2sInfo = if (epoch == 0) "openmirror-v1-d2s-enc" else "openmirror-v1-d2s-enc-e$epoch"
    val s2dInfo = if (epoch == 0) "openmirror-v1-s2d-enc" else "openmirror-v1-s2d-enc-e$epoch"
    return Pair(
        EncryptionKey(expandHkdf(sharedSecret, d2sInfo)),
        EncryptionKey(expandHkdf(sharedSecret, s2dInfo)),
    )
}

private fun expandHkdf(sharedSecret: ByteArray, info: String): ByteArray {
    return try {
        val hkdf = HKDFBytesGenerator(SHA256Digest())
        hkdf.init(
            HKDFParameters(
                sharedSecret,
                "openmirror-v1".toByteArray(Charsets.UTF_8),
                info.toByteArray(Charsets.UTF_8),
            ),
        )
        val out = ByteArray(ENC_KEY_LEN)
        hkdf.generateBytes(out, 0, out.size)
        out
    } catch (e: Exception) {
        throw ProtocolException("key derivation failed", e)
    }
}

class Ciphertext(val data: ByteArray, val tag: ByteArray)

fun encrypt(key: EncryptionKey, nonce: ByteArray, aad: ByteArray, plaintext: ByteArray): Ciphertext {
    if (nonce.size != NONCE_LEN) {
        throw ProtocolException("invalid nonce length: ${nonce.size}")
    }
    return try {
        val cipher = ChaCha20Poly1305()
        cipher.init(true, AEADParameters(KeyParameter(key.bytes), TAG_LEN * 8, nonce, aad))
        val out = ByteArray(cipher.getOutputSize(plaintext.size))
        var len = cipher.processBytes(plaintext, 0, plaintext.size, out, 0)
        len += cipher.doFinal(out, len)
        val total = out.copyOf(len)
        Ciphertext(total.copyOfRange(0, total.size - TAG_LEN), total.copyOfRange(total.size - TAG_LEN, total.size))
    } catch (e: Exception) {
        throw ProtocolException("encryption failed", e)
    }
}

fun decrypt(key: EncryptionKey, nonce: ByteArray, aad: ByteArray, ciphertext: Ciphertext): ByteArray {
    if (nonce.size != NONCE_LEN) {
        throw ProtocolException("invalid nonce length: ${nonce.size}")
    }
    if (ciphertext.tag.size != TAG_LEN) {
        throw ProtocolException("invalid tag length: ${ciphertext.tag.size}")
    }
    return try {
        val input = ciphertext.data + ciphertext.tag
        val cipher = ChaCha20Poly1305()
        cipher.init(false, AEADParameters(KeyParameter(key.bytes), TAG_LEN * 8, nonce, aad))
        val out = ByteArray(cipher.getOutputSize(input.size))
        var len = cipher.processBytes(input, 0, input.size, out, 0)
        len += cipher.doFinal(out, len)
        out.copyOf(len)
    } catch (e: Exception) {
        throw ProtocolException("decryption failed", e)
    }
}

class Fingerprint(bytes: ByteArray) {
    val bytes: ByteArray = bytes.copyOf()

    init {
        if (bytes.size != FINGERPRINT_LEN) {
            throw ProtocolException("invalid fingerprint length: ${bytes.size}")
        }
    }

    override fun equals(other: Any?): Boolean =
        other is Fingerprint && bytes.contentEquals(other.bytes)

    override fun hashCode(): Int = bytes.contentHashCode()
}

internal fun compareUnsigned(a: ByteArray, b: ByteArray): Int {
    val length = minOf(a.size, b.size)
    for (i in 0 until length) {
        val av = a[i].toInt() and 0xFF
        val bv = b[i].toInt() and 0xFF
        if (av != bv) return av - bv
    }
    return a.size - b.size
}

fun computeCombinedFingerprint(publicKeyA: PublicKey, publicKeyB: PublicKey): Fingerprint {
    val (first, second) = if (compareUnsigned(publicKeyA.bytes, publicKeyB.bytes) <= 0) {
        publicKeyA.bytes to publicKeyB.bytes
    } else {
        publicKeyB.bytes to publicKeyA.bytes
    }
    return Fingerprint(MessageDigest.getInstance("SHA-256").digest(first + second))
}

fun fingerprintToSasString(fingerprint: Fingerprint): String =
    fingerprint.bytes.copyOfRange(0, 6).joinToString(" ") { SAS_WORDLIST[it.toInt() and 0xFF] }

fun fingerprintToSasDigits(fingerprint: Fingerprint): String {
    val bytes = fingerprint.bytes
    val value = ((bytes[0].toLong() and 0xFF) shl 24) or
        ((bytes[1].toLong() and 0xFF) shl 16) or
        ((bytes[2].toLong() and 0xFF) shl 8) or
        (bytes[3].toLong() and 0xFF)
    return "%06d".format(value % 1_000_000L)
}
