package com.openmirror.server

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import java.util.Base64

class WireCryptoTest {

    private val vectors: JSONObject by lazy {
        val stream = javaClass.classLoader!!.getResourceAsStream("crypto-vectors.json")
            ?: throw RuntimeException("crypto-vectors.json not found")
        JSONObject(String(stream.readBytes()))
    }

    private fun b64(key: String): ByteArray = Base64.getDecoder().decode(vectors.getString(key))

    @Test
    fun hkdfMatchesRustVectors() {
        val shared = b64("shared_secret_base64")
        assertEquals(
            vectors.getString("d2s_key_base64"),
            Base64.getEncoder().encodeToString(
                hkdfSha256("openmirror-v1".toByteArray(), shared, "openmirror-v1-d2s-enc".toByteArray(), 32)
            )
        )
        assertEquals(
            vectors.getString("s2d_key_base64"),
            Base64.getEncoder().encodeToString(
                hkdfSha256("openmirror-v1".toByteArray(), shared, "openmirror-v1-s2d-enc".toByteArray(), 32)
            )
        )
    }

    @Test
    fun sasFingerprintMatchesRustVectorAndIsSymmetric() {
        val alice = b64("alice_public_base64")
        val bob = b64("bob_public_base64")
        assertEquals(vectors.getString("android_sas_hex"), computeSasFingerprint(alice, bob))
        assertEquals(computeSasFingerprint(alice, bob), computeSasFingerprint(bob, alice))
        assertEquals(vectors.getString("sas_words"), computeSasWords(alice, bob))
        assertEquals(computeSasWords(alice, bob), computeSasWords(bob, alice))
    }
}
