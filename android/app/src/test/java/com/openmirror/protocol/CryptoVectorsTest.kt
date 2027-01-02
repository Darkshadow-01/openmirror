package com.openmirror.protocol

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.fail
import org.junit.Test
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** Consumes the unchanged Rust/Kotlin shared crypto vectors. */
class CryptoVectorsTest {
    private val vectors = Fixtures.loadJson("crypto-vectors.json")

    private fun fixedKeyPair(field: String): KeyPair =
        KeyPair.fromPrivateBytes(Fixtures.hexToBytes(vectors[field]!!.jsonPrimitive.content))

    @Test
    fun x25519AndHkdfMatchSharedVectors() {
        val alice = fixedKeyPair("alice_private_hex")
        val bob = fixedKeyPair("bob_private_hex")
        assertArrayEquals(
            Fixtures.b64StdDecode(vectors["alice_public_base64"]!!.jsonPrimitive.content),
            alice.public.bytes,
        )
        assertArrayEquals(
            Fixtures.b64StdDecode(vectors["bob_public_base64"]!!.jsonPrimitive.content),
            bob.public.bytes,
        )

        val shared = computeSharedSecret(alice.privateBytes(), bob.public)
        assertArrayEquals(
            Fixtures.b64StdDecode(vectors["shared_secret_base64"]!!.jsonPrimitive.content),
            shared,
        )
        assertArrayEquals(
            shared,
            computeSharedSecret(bob.privateBytes(), alice.public),
        )

        val (d2s, s2d) = deriveSessionKeys(shared)
        assertArrayEquals(
            Fixtures.b64StdDecode(vectors["d2s_key_base64"]!!.jsonPrimitive.content),
            d2s.bytes,
        )
        assertArrayEquals(
            Fixtures.b64StdDecode(vectors["s2d_key_base64"]!!.jsonPrimitive.content),
            s2d.bytes,
        )
    }

    @Test
    fun lowOrderX25519PublicKeyIsRejected() {
        val alice = fixedKeyPair("alice_private_hex")
        val lowOrder = PublicKey(
            Fixtures.b64StdDecode(vectors["low_order_public_key_base64"]!!.jsonPrimitive.content),
        )
        try {
            computeSharedSecret(alice.privateBytes(), lowOrder)
            fail("all-zero X25519 shared secret must be rejected")
        } catch (_: ProtocolException) {
            // expected
        }
    }

    @Test
    fun fingerprintSasAndAeadMatchSharedVectors() {
        val alice = fixedKeyPair("alice_private_hex")
        val bob = fixedKeyPair("bob_private_hex")
        val fingerprint = computeCombinedFingerprint(alice.public, bob.public)
        assertEquals(
            vectors["combined_fingerprint_hex"]!!.jsonPrimitive.content,
            Fixtures.bytesToHex(fingerprint.bytes),
        )
        assertEquals(
            vectors["sas_words"]!!.jsonPrimitive.content,
            fingerprintToSasString(fingerprint),
        )
        assertEquals("130942", fingerprintToSasDigits(fingerprint))
        assertEquals(
            fingerprintToSasString(fingerprint),
            fingerprintToSasString(computeCombinedFingerprint(bob.public, alice.public)),
        )

        val shared = computeSharedSecret(alice.privateBytes(), bob.public)
        val (d2s, _) = deriveSessionKeys(shared)
        val aead = vectors["aead_encrypt"]!!.jsonObject
        val nonce = Fixtures.hexToBytes(aead["nonce_hex"]!!.jsonPrimitive.content)
        val aad = Fixtures.b64StdDecode(aead["aad_base64"]!!.jsonPrimitive.content)
        val plaintext = Fixtures.b64StdDecode(aead["plaintext_base64"]!!.jsonPrimitive.content)
        val ciphertext = encrypt(d2s, nonce, aad, plaintext)

        assertArrayEquals(
            Fixtures.b64StdDecode(aead["ciphertext_data_base64"]!!.jsonPrimitive.content),
            ciphertext.data,
        )
        assertEquals(
            aead["ciphertext_tag_hex"]!!.jsonPrimitive.content,
            Fixtures.bytesToHex(ciphertext.tag),
        )
        assertArrayEquals(plaintext, decrypt(d2s, nonce, aad, ciphertext))

        val tampered = Ciphertext(ciphertext.data, ciphertext.tag.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() })
        try {
            decrypt(d2s, nonce, aad, tampered)
            fail("tampered tag must fail")
        } catch (_: ProtocolException) {
            // expected
        }

        // Sanity: different AAD must also fail.
        try {
            decrypt(d2s, nonce, aad + byteArrayOf(0), ciphertext)
            fail("tampered AAD must fail")
        } catch (_: ProtocolException) {
            // expected
        }
    }

    @Test
    fun nonceLayoutIsBigEndianSeqThenStreamId() {
        val nonce = Nonce.fromSeqAndStream(1uL, 1)
        assertEquals("000000000000000100000001", Fixtures.bytesToHex(nonce))
        assertFalse(nonce.isEmpty())
    }
}
