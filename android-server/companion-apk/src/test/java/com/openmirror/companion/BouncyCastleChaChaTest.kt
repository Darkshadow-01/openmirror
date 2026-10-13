package com.openmirror.companion

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * F5 — BouncyCastle ChaCha20-Poly1305 fallback, the only AEAD path on API
 * 26–27 (`javax.crypto` "ChaCha20-Poly1305" is API 28+). On a JVM the
 * production selector would pick javax, so these tests drive the BC
 * functions directly (they are `internal` for exactly this reason).
 *
 * Vector: RFC 8439 §2.8.2 "Example and Test Vector for
 * AEAD_CHACHA20_POLY1305" (verified against the RFC text).
 */
class BouncyCastleChaChaTest {

    private fun hex(hex: String): ByteArray =
        hex.chunked(2).map { it.toInt(16).toByte() }.toByteArray()

    // --- RFC 8439 §2.8.2 inputs ------------------------------------------

    private val key = hex("808182838485868788898a8b8c8d8e8f" + "909192939495969798999a9b9c9d9e9f")
    private val nonce = hex("070000004041424344454647") // fixed-common part + IV
    private val aad = hex("50515253c0c1c2c3c4c5c6c7")
    private val plaintext = (
        "Ladies and Gentlemen of the class of '99: If I could offer you " +
            "only one tip for the future, sunscreen would be it."
        ).toByteArray()
    private val rfcCiphertext = hex(
        "d31a8d34648e60db7b86afbc53ef7ec2" +
            "a4aded51296e08fea9e2b5a736ee62d6" +
            "3dbea45e8ca9671282fafb69da92728b" +
            "1a71de0a9e060b2905d6a5b67ecd3b36" +
            "92ddbd7f2d778b8c9803aee328091b58" +
            "fab324e4fad675945585808b4831d7bc" +
            "3ff4def08e4b7a9de576d26586cec64b" +
            "6116"
    )
    private val rfcTag = hex("1ae10b594f09e26a7e902ecbd0600691")

    @Test
    fun bcEncryptMatchesRfc8439Vector() {
        val enc = CryptoHelper.tryBouncyCastleEncrypt(key, nonce, aad, plaintext)
        assertNotNull("BC encrypt returned null", enc)
        assertArrayEquals("ciphertext drifted from RFC 8439 §2.8.2", rfcCiphertext, enc!!.data)
        assertArrayEquals("tag drifted from RFC 8439 §2.8.2", rfcTag, enc.tag)
    }

    @Test
    fun bcDecryptOpensRfc8439Vector() {
        val out = CryptoHelper.tryBouncyCastleDecrypt(
            key, nonce, aad, CryptoHelper.EncryptedData(rfcCiphertext, rfcTag)
        )
        assertNotNull("BC decrypt rejected an honest RFC vector (old F5 failure mode)", out)
        assertArrayEquals(plaintext, out)
    }

    @Test
    fun bcRoundtripAcrossBlockBoundaryLengths() {
        // Cover the 64-byte ChaCha20 block boundary and BC's 80-byte internal
        // buffer, plus empty/short frames: the old encrypt path threw
        // OutputLengthException for every plaintext that wasn't a 64-byte
        // multiple, dropping nearly every frame on API 26–27.
        for (len in intArrayOf(0, 1, 15, 16, 63, 64, 65, 79, 80, 81, 114, 127, 128, 129)) {
            val msg = ByteArray(len) { (it * 31 + 7).toByte() }
            val enc = CryptoHelper.tryBouncyCastleEncrypt(key, nonce, aad, msg)
            assertNotNull("encrypt failed at len=$len", enc)
            assertEquals("ciphertext length must equal plaintext length", len, enc!!.data.size)
            assertEquals("tag must be 16 bytes", 16, enc.tag.size)
            val dec = CryptoHelper.tryBouncyCastleDecrypt(key, nonce, aad, enc)
            assertNotNull("decrypt failed at len=$len", dec)
            assertArrayEquals("roundtrip mismatch at len=$len", msg, dec)
        }
    }

    @Test
    fun bcTamperedCiphertextReturnsNull() {
        val tampered = rfcCiphertext.copyOf().also { it[0] = (it[0] + 1).toByte() }
        assertNull(
            "flipped ciphertext byte must fail AEAD verification",
            CryptoHelper.tryBouncyCastleDecrypt(
                key, nonce, aad, CryptoHelper.EncryptedData(tampered, rfcTag)
            )
        )
    }

    @Test
    fun bcTamperedTagOrAadReturnsNull() {
        val tamperedTag = rfcTag.copyOf().also { it[15] = (it[15] + 1).toByte() }
        assertNull(
            "flipped tag byte must fail AEAD verification",
            CryptoHelper.tryBouncyCastleDecrypt(
                key, nonce, aad, CryptoHelper.EncryptedData(rfcCiphertext, tamperedTag)
            )
        )
        val wrongAad = aad.copyOf().also { it[0] = (it[0] + 1).toByte() }
        assertNull(
            "AAD mismatch must fail AEAD verification",
            CryptoHelper.tryBouncyCastleDecrypt(
                key, nonce, wrongAad, CryptoHelper.EncryptedData(rfcCiphertext, rfcTag)
            )
        )
    }
}
