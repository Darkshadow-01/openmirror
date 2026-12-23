package com.openmirror.server

import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Base64

/** Cross-language QR pairing URI + HMAC proof vectors (Rust source of truth). */
class QrPairingTest {

    private val vectors: JSONObject by lazy {
        val stream = javaClass.classLoader!!.getResourceAsStream("crypto-vectors.json")
            ?: throw RuntimeException("crypto-vectors.json not found")
        JSONObject(String(stream.readBytes()))
    }

    @Test
    fun uriAndProofMatchRustVector() {
        val uri = vectors.getString("qr_pairing_uri")
        val desktop = Base64.getDecoder().decode(vectors.getString("alice_public_base64"))
        val device = Base64.getDecoder().decode(vectors.getString("bob_public_base64"))
        val offer = QrPairingOffer.parseUri(uri)
        assertNotNull(offer)
        offer!!
        assertArrayEquals(desktop, offer.desktopPublic)
        assertEquals("192.168.1.20", offer.host)
        assertEquals(7200, offer.port)
        assertEquals(0x22, offer.secret[0].toInt())
        assertEquals(1_700_000_000_000L, offer.expiresAtMs)
        assertEquals(uri, offer.encodeUri())

        val proof = offer.proofFor(device)
        assertNotNull(proof)
        assertEquals(vectors.getString("qr_pairing_proof_hex"), hex(proof!!))
        assertTrue(verifyPairingProofMac(offer, device, proof))

        val ack = pairingAckPayload()
        assertEquals(vectors.getString("qr_pairing_ack_hex"), hex(ack))
        assertTrue(pairingAckValid(ack))
        assertFalse(pairingAckValid(byteArrayOf(2)))
        assertEquals(1, QR_PAIRING_PROOF_VERSION)
        assertEquals(1, QR_PAIRING_URI_VERSION)
    }

    @Test
    fun proofRejectsWrongIdentitySecretExpiryAndVersion() {
        val uri = vectors.getString("qr_pairing_uri")
        val device = Base64.getDecoder().decode(vectors.getString("bob_public_base64"))
        val offer = QrPairingOffer.parseUri(uri)!!
        val proof = offer.proofFor(device)!!

        val otherDevice = device.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() }
        assertFalse(verifyPairingProofMac(offer, otherDevice, proof))

        val wrongSecret = offer.copy(secret = ByteArray(16) { 0x33 })
        assertFalse(verifyPairingProofMac(wrongSecret, device, proof))

        val laterExpiry = offer.copy(expiresAtMs = offer.expiresAtMs + 1)
        assertFalse(verifyPairingProofMac(laterExpiry, device, proof))

        val wrongVersion = proof.copyOf().also { it[0] = 2 }
        assertFalse(verifyPairingProofMac(offer, device, wrongVersion))
        assertFalse(verifyPairingProofMac(offer, device, proof.copyOf(proof.size - 1)))
        assertFalse(verifyPairingProofMac(offer, device, ByteArray(4)))
        assertFalse(offer.isExpired(offer.expiresAtMs - 1))
        assertTrue(offer.isExpired(offer.expiresAtMs))
    }

    @Test
    fun strictParserRejectsMalformedUris() {
        val uri = vectors.getString("qr_pairing_uri")
        val malformed = listOf(
            uri.replaceFirst("openmirror://", "http://"),
            uri.replace("&port=7200", ""),
            uri.replace("port=7200", "port=7200&port=7200"),
            uri.replace("&exp=", "&extra=1&exp="),
            uri.replace("host=192.168.1.20", "host=bad/host"),
            uri.replace("secret=", "secret=AAAA"),
            uri.replace("?v=1", "?v=2"),
            uri.replace("&port=7200", "&port=0"),
            "$uri&",
        )
        for (case in malformed) {
            assertNull("malformed URI accepted: $case", QrPairingOffer.parseUri(case))
        }
    }

    private fun hex(bytes: ByteArray): String =
        bytes.joinToString("") { "%02x".format(it) }
}
