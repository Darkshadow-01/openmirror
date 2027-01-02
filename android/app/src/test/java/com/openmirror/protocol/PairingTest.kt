package com.openmirror.protocol

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

private fun expectProtocolFailure(block: () -> Unit) {
    try {
        block()
        fail("expected ProtocolException")
    } catch (_: ProtocolException) {
        // expected
    }
}

class PairingTest {
    @Test
    fun payloadExpiryBoundariesAndValidation() {
        val hostKey = KeyPair.generate().public
        val issued = 1_000L
        val payload = PairingPayload.withToken("10.0.0.2", 5000, hostKey, ByteArray(16), issued, 5)
        assertEquals(1005L, payload.expiresAt)
        assertFalse(payload.isExpired(1004))
        assertTrue(payload.isExpired(1005))
        payload.validate(1004)
        expectProtocolFailure { payload.validate(1005) }

        expectProtocolFailure {
            PairingPayload.withToken("10.0.0.2", 5000, hostKey, ByteArray(16), issued, 0)
        }
        expectProtocolFailure {
            PairingPayload.withToken(
                "10.0.0.2", 5000, hostKey, ByteArray(16), issued, MAX_PAIRING_TTL_SECS + 1,
            )
        }
        expectProtocolFailure {
            PairingPayload.withToken("10.0.0.2", 5000, hostKey, ByteArray(16), issued, -1)
        }
        expectProtocolFailure {
            PairingPayload.withToken("10.0.0.2", 5000, hostKey, ByteArray(15), issued, 5)
        }

        val json = payload.encode()
        expectProtocolFailure {
            PairingPayload.decode(json.replace("\"version\":1", "\"version\":2"))
        }
        expectProtocolFailure {
            PairingPayload.decode(json.replace("\"port\":5000", "\"port\":0"))
        }
        expectProtocolFailure {
            PairingPayload.decode(json.replace("\"address\":\"10.0.0.2\"", "\"address\":\"\""))
        }
        expectProtocolFailure {
            PairingPayload.decode(json.replace("\"expires_at\":1005", "\"expires_at\":1000"))
        }
        expectProtocolFailure {
            PairingPayload.decode(json.replace("\"expires_at\":1005", "\"expires_at\":1301"))
        }
        expectProtocolFailure { PairingPayload.decode("{\"not\":\"json\"}") }
        expectProtocolFailure { PairingPayload.decode("{not json}") }

        // serde ignores unknown fields; Kotlin matches so future versions can add fields safely.
        val withExtra = json.dropLast(1) + ",\"future\":true}"
        assertEquals(payload, PairingPayload.decode(withExtra))
    }

    @Test
    fun expiredPairingAndBadTokenLeaveNoTrust() {
        val hostId = KeyPair.generate()
        val companionId = KeyPair.generate()
        val now = 1000L
        val payload = PairingPayload.generate("127.0.0.1", 9000, hostId.public, now)
        val host = PairingHost(hostId, payload)

        val otherPayload = PairingPayload.generate("127.0.0.1", 9000, hostId.public, now)
        val wrongTokenCompanion = PairingCompanion(companionId, otherPayload, now)
        expectProtocolFailure { host.handleHello(wrongTokenCompanion.hello(), now) }

        val late = payload.expiresAt
        val companion = PairingCompanion(companionId, payload, now)
        expectProtocolFailure { host.handleHello(companion.hello(), late) }
        expectProtocolFailure { PairingCompanion(companionId, payload, late) }

        assertNull(host.trustedPeer())
        assertFalse(host.isComplete())
        assertNull(companion.trustedPeer())
        val store = InMemoryTrustStore()
        assertTrue(store.list().isEmpty())
    }

    @Test
    fun usbPairingHandshakesRejectLowOrderX25519PeerKeys() {
        val hostId = KeyPair.generate()
        val companionId = KeyPair.generate()
        val lowOrder = PublicKey(ByteArray(32))

        val host = PairingHost(hostId)
        expectProtocolFailure {
            host.handleHello(
                PairingMessage.Hello(1, Role.COMPANION, companionId.public, lowOrder, null),
                1_000,
            )
        }

        val companion = PairingCompanion.forUsb(companionId, 1_000)
        expectProtocolFailure {
            companion.handleResponse(
                PairingMessage.Response(1, Role.HOST, hostId.public, lowOrder, null),
            )
        }
    }

    @Test
    fun bothSidesMustConfirmMatchingSasAndMacs() {
        val hostId = KeyPair.generate()
        val companionId = KeyPair.generate()
        val now = 1000L
        val payload = PairingPayload.generate("127.0.0.1", 9000, hostId.public, now)
        val host = PairingHost(hostId, payload)
        val companion = PairingCompanion(companionId, payload, now)
        val response = host.handleHello(companion.hello(), now)
        companion.handleResponse(response)
        assertEquals(host.sas(), companion.sas())
        assertEquals(host.sasDigits(), companion.sasDigits())

        expectProtocolFailure { host.sessionKeys() }
        expectProtocolFailure { companion.sessionKeys() }
        val companionConfirm = companion.confirmSas()
        expectProtocolFailure {
            host.handleConfirm(
                PairingMessage.Confirm(
                    companionConfirm.version,
                    companionConfirm.role,
                    companionConfirm.sasConfirmed,
                    companionConfirm.confirmMac.copyOf().also { mac -> mac[0] = (mac[0].toInt() xor 1).toByte() },
                ),
            )
        }
        expectProtocolFailure {
            companion.handleConfirm(PairingMessage.Confirm(1, Role.HOST, false, ByteArray(32)))
        }
        expectProtocolFailure { companion.confirmSas() }
        host.handleConfirm(companionConfirm)
        assertNull(host.trustedPeer())
        val hostConfirm = host.confirmSas()
        expectProtocolFailure { host.confirmSas() }
        companion.handleConfirm(hostConfirm)
        assertTrue(host.isComplete())
        assertTrue(companion.isComplete())
        assertEquals(companionId.public, host.trustedPeer()!!.publicKey)
        assertEquals(hostId.public, companion.trustedPeer()!!.publicKey)
        assertArrayEquals(host.sessionKeys().companionToHost.bytes, companion.sessionKeys().companionToHost.bytes)
    }

    @Test
    fun responseMustMatchScannedHostKeyAndTokenProof() {
        val hostId = KeyPair.generate()
        val otherHostId = KeyPair.generate()
        val companionId = KeyPair.generate()
        val now = 1000L
        val token = ByteArray(16) { 9 }
        val scanned = PairingPayload.withToken("127.0.0.1", 9000, hostId.public, token, now, 120)
        val companion = PairingCompanion(companionId, scanned, now)
        val hello = companion.hello()

        // A different Host reusing the scanned token produces a proof bound to its own keys.
        val otherPayload =
            PairingPayload.withToken("127.0.0.1", 9000, otherHostId.public, token, now, 120)
        val otherHost = PairingHost(otherHostId, otherPayload)
        val wrongHostResponse = otherHost.handleHello(hello, now)
        expectProtocolFailure { companion.handleResponse(wrongHostResponse) }

        val realHost = PairingHost(hostId, scanned)
        val response = realHost.handleHello(hello, now)
        val badProof = PairingMessage.Response(
            response.version,
            response.role,
            response.identityPublicKey,
            response.ephemeralPublicKey,
            response.tokenProof!!.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() },
        )
        expectProtocolFailure { companion.handleResponse(badProof) }
        companion.handleResponse(response)
        assertEquals(realHost.sas(), companion.sas())
    }

    @Test
    fun handlerRejectsUnexpectedRolesVersionsAndDuplicates() {
        val hostId = KeyPair.generate()
        val companionId = KeyPair.generate()
        val now = 1000L
        val payload = PairingPayload.generate("127.0.0.1", 9000, hostId.public, now)
        val host = PairingHost(hostId, payload)
        val companion = PairingCompanion(companionId, payload, now)
        val hello = companion.hello()
        expectProtocolFailure {
            host.handleHello(PairingMessage.Hello(2, hello.role, hello.identityPublicKey, hello.ephemeralPublicKey, hello.tokenProof), now)
        }
        expectProtocolFailure {
            host.handleHello(PairingMessage.Hello(1, Role.HOST, hello.identityPublicKey, hello.ephemeralPublicKey, hello.tokenProof), now)
        }
        val response = host.handleHello(hello, now)
        expectProtocolFailure { host.handleHello(hello, now) }
        companion.handleResponse(response)
        expectProtocolFailure { companion.handleResponse(response) }
        expectProtocolFailure {
            companion.handleConfirm(PairingMessage.Confirm(1, Role.COMPANION, true, ByteArray(32)))
        }
        expectProtocolFailure {
            companion.handleConfirm(PairingMessage.Confirm(2, Role.HOST, true, ByteArray(32)))
        }
        expectProtocolFailure {
            host.handleConfirm(PairingMessage.Confirm(1, Role.HOST, true, ByteArray(32)))
        }
        expectProtocolFailure { PairingPayload.generate("127.0.0.1", 9000, companionId.public, now).let { PairingHost(hostId, it) } }
        expectProtocolFailure { PairingCompanion(companionId, payload, payload.expiresAt) }
    }

    @Test
    fun trustStorePinsListsSortsAndForgetsLocally() {
        val a = TrustedPeer(KeyPair.fromPrivateBytes(ByteArray(32) { 0x02 }).public, "Pixel", Endpoint("10.0.0.2", 47654), 10)
        val b = TrustedPeer(KeyPair.fromPrivateBytes(ByteArray(32) { 0x7f }).public, "Tablet", null, 20)
        val store = InMemoryTrustStore()
        store.add(a)
        store.add(b)
        assertTrue(store.contains(a.publicKey))
        assertEquals(a, store.get(a.publicKey))
        assertEquals(2, store.list().size)
        assertEquals(
            listOf(a, b).sortedWith { x, y -> compareUnsigned(x.publicKey.bytes, y.publicKey.bytes) },
            store.list(),
        )
        assertTrue(store.forget(a.publicKey))
        assertFalse(store.remove(a.publicKey))
        assertNull(store.get(a.publicKey))
        assertEquals(listOf(b), store.list())
        assertNotEquals(a.publicKey, b.publicKey)
    }

    @Test
    fun usbPairingOmitsTokenProofAndPinsTrustAfterBothConfirm() {
        val hostId = KeyPair.generate()
        val companionId = KeyPair.generate()
        val now = 2000L
        val host = PairingHost(hostId)
        val companion = PairingCompanion.forUsb(companionId, now)
        assertNull(host.payload)
        assertNull(companion.payload)

        val hello = companion.hello()
        assertNull(hello.tokenProof)
        val helloJson = String(encodePairingMessage(hello), Charsets.UTF_8)
        assertFalse(helloJson.contains("token_proof"))
        assertEquals(hello, decodePairingMessage(helloJson.toByteArray()))

        val response = host.handleHello(hello, now)
        assertNull(response.tokenProof)
        val responseJson = String(encodePairingMessage(response), Charsets.UTF_8)
        assertFalse(responseJson.contains("token_proof"))
        companion.handleResponse(response)
        assertEquals(host.sas(), companion.sas())
        assertEquals(host.sasDigits(), companion.sasDigits())
        assertNull(host.trustedPeer())
        assertNull(companion.trustedPeer())
        expectProtocolFailure { companion.sessionKeys() }

        val companionConfirm = companion.confirmSas()
        host.handleConfirm(companionConfirm)
        assertNull(host.trustedPeer())
        val hostConfirm = host.confirmSas()
        companion.handleConfirm(hostConfirm)
        assertTrue(host.isComplete())
        assertTrue(companion.isComplete())
        assertEquals(companionId.public, host.trustedPeer()!!.publicKey)
        assertEquals(hostId.public, companion.trustedPeer()!!.publicKey)
        assertNull(companion.trustedPeer()!!.endpoint)
        assertEquals(
            host.sessionKeys().companionToHost.bytes.toList(),
            companion.sessionKeys().companionToHost.bytes.toList(),
        )
        expectProtocolFailure {
            PairingHost(hostId).handleHello(
                PairingMessage.Hello(
                    1,
                    Role.COMPANION,
                    companionId.public,
                    companionId.public,
                    ByteArray(32),
                ),
                now,
            )
        }
        // QR Host must reject a USB hello with no token proof.
        val payload = PairingPayload.generate("127.0.0.1", 9000, hostId.public, now)
        expectProtocolFailure { PairingHost(hostId, payload).handleHello(hello, now) }
    }
}
