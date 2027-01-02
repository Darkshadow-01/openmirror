package com.openmirror.protocol

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

private fun expectSessionFailure(block: () -> Unit) {
    try {
        block()
        fail("expected ProtocolException")
    } catch (_: ProtocolException) {
        // expected
    }
}

class SessionTest {
    private fun keys(): SessionKeys = SessionKeys.derive(ByteArray(32) { 42 })

    @Test
    fun encryptedSessionRejectsTamperReplayRollbackAndWrongDirection() {
        val host = EncryptedSession(keys(), Role.HOST)
        val companion = EncryptedSession(keys(), Role.COMPANION)
        val control = Frame(FrameKind.CONTROL, encodeControl(ControlEvent.Nav(NavAction.BACK)))

        val sealed = host.seal(control)
        assertEquals(FrameKind.CONTROL, sealed.kind)
        assertEquals(1uL, readSeqLe(sealed.payload))
        assertEquals(control, companion.open(sealed))
        expectSessionFailure { companion.open(sealed) }

        val second = host.seal(Frame(FrameKind.HEARTBEAT, byteArrayOf(1, 2, 3)))
        assertEquals(2uL, readSeqLe(second.payload))

        val tampered = Frame(second.kind, second.payload.copyOf().also { it[10] = (it[10].toInt() xor 0x80).toByte() })
        expectSessionFailure { companion.open(tampered) }
        val wrongKind = Frame(FrameKind.VIDEO, second.payload)
        expectSessionFailure { companion.open(wrongKind) }
        val badSeq = Frame(second.kind, second.payload.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() })
        expectSessionFailure { companion.open(badSeq) }

        // Failed opens must not advance the replay guard; the genuine frame still opens.
        assertEquals(byteArrayOf(1, 2, 3).toList(), companion.open(second).payload.toList())
        expectSessionFailure { companion.open(second) }
        expectSessionFailure { companion.open(sealed) }

        val wrongSide = EncryptedSession(keys(), Role.HOST)
        expectSessionFailure { wrongSide.open(sealed) }

        val short = Frame(FrameKind.HEARTBEAT, ByteArray(23))
        expectSessionFailure { companion.open(short) }
        val malformed = Frame(FrameKind.HEARTBEAT, ByteArray(0))
        expectSessionFailure { companion.open(malformed) }
    }

    @Test
    fun replayGuardTracksEpochAndStreamIndependently() {
        val guard = ReplayGuard()
        assertFalse(guard.check(0uL, 1, 0))
        assertEquals(0uL, guard.lastSeq(1, 0))
        assertTrue(guard.check(1uL, 1, 0))
        assertFalse(guard.check(1uL, 1, 0))
        assertFalse(guard.check(0uL, 1, 0))
        assertTrue(guard.check(2uL, 1, 0))
        assertTrue(guard.check(1uL, 2, 0))
        assertEquals(2uL, guard.lastSeq(1, 0))
        assertEquals(1uL, guard.lastSeq(2, 0))
        assertEquals(0uL, guard.lastSeq(1, 1))
        guard.reset()
        assertFalse(guard.check(0uL, 1, 0))
        assertTrue(guard.check(1uL, 1, 0))
    }

    @Test
    fun handshakesRejectLowOrderX25519PeerKeys() {
        val hostId = KeyPair.generate()
        val companionId = KeyPair.generate()
        val lowOrder = PublicKey(ByteArray(32))

        val responder = SessionResponder(hostId, Role.HOST)
        val store = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Pixel", null, 100))
        }
        expectSessionFailure {
            responder.handleHello(
                SessionHandshakeMessage.Hello(
                    1,
                    Role.COMPANION,
                    companionId.public,
                    lowOrder,
                ),
                store,
            )
        }

        val initiator = SessionInitiator(companionId, Role.COMPANION, hostId.public)
        expectSessionFailure {
            initiator.handleResponse(
                SessionHandshakeMessage.Response(1, Role.HOST, hostId.public, lowOrder),
            )
        }
    }

    @Test
    fun sessionHandshakeReconnectPinsTrustAndRejectsOutsiders() {
        val hostId = KeyPair.generate()
        val companionId = KeyPair.generate()
        val hostStore = InMemoryTrustStore()
        val peerRecord = TrustedPeer(companionId.public, "Pixel 9", null, 100)
        hostStore.add(peerRecord)

        val initiator = SessionInitiator(companionId, Role.COMPANION, hostId.public)
        val responder = SessionResponder(hostId, Role.HOST)
        val hello = initiator.hello()
        val helloBytes = encodeSessionHandshake(hello)
        val decodedHello = decodeSessionHandshake(helloBytes) as SessionHandshakeMessage.Hello
        assertEquals(hello, decodedHello)
        expectSessionFailure { initiator.sessionKeys() }

        val response = responder.handleHello(decodedHello, hostStore)
        val decodedResponse =
            decodeSessionHandshake(encodeSessionHandshake(response)) as SessionHandshakeMessage.Response
        initiator.handleResponse(decodedResponse)
        expectSessionFailure { initiator.handleResponse(decodedResponse) }
        expectSessionFailure { responder.handleHello(decodedHello, hostStore) }
        expectSessionFailure { initiator.sessionKeys() }

        val initiatorConfirm = initiator.confirm()
        val responderConfirm = responder.confirm()
        expectSessionFailure {
            initiator.handleConfirm(
                SessionHandshakeMessage.Confirm(
                    responderConfirm.version,
                    responderConfirm.role,
                    responderConfirm.keyConfirmation.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() },
                ),
            )
        }
        responder.handleConfirm(initiatorConfirm)
        initiator.handleConfirm(responderConfirm)
        expectSessionFailure { responder.handleConfirm(initiatorConfirm) }
        expectSessionFailure { initiator.handleConfirm(responderConfirm) }
        assertTrue(initiator.isComplete())
        assertTrue(responder.isComplete())
        assertEquals(peerRecord, responder.peer())
        assertArrayEquals(initiator.sessionKeys().companionToHost.bytes, responder.sessionKeys().companionToHost.bytes)
        assertArrayEquals(initiator.sessionKeys().hostToCompanion.bytes, responder.sessionKeys().hostToCompanion.bytes)

        // First session produces a ciphertext that must not open under a fresh reconnect's keys.
        val oldHostSession = EncryptedSession(responder.sessionKeys(), Role.HOST)
        val oldSealed = oldHostSession.seal(Frame(FrameKind.HEARTBEAT, byteArrayOf(0xAB.toByte(), 0xCD.toByte())))

        val initiator2 = SessionInitiator(companionId, Role.COMPANION, hostId.public)
        val responder2 = SessionResponder(hostId, Role.HOST)
        val response2 = responder2.handleHello(initiator2.hello(), hostStore)
        initiator2.handleResponse(response2)
        responder2.handleConfirm(initiator2.confirm())
        initiator2.handleConfirm(responder2.confirm())
        val newCompanionSession = EncryptedSession(initiator2.sessionKeys(), Role.COMPANION)
        expectSessionFailure { newCompanionSession.open(oldSealed) }
        val newHostSession = EncryptedSession(responder2.sessionKeys(), Role.HOST)
        val ping = Frame(FrameKind.HEARTBEAT, byteArrayOf(0x12, 0x34))
        assertEquals(ping, newCompanionSession.open(newHostSession.seal(ping)))

        // Wrong pinned identity / untrusted hello / revoked trust.
        val otherId = KeyPair.generate()
        expectSessionFailure {
            initiator2.handleResponse(
                SessionHandshakeMessage.Response(1, Role.HOST, otherId.public, otherId.public),
            )
        }

        val outsider = SessionInitiator(otherId, Role.COMPANION, hostId.public)
        val outsiderHello = outsider.hello()
        val responder3 = SessionResponder(hostId, Role.HOST)
        expectSessionFailure { responder3.handleHello(outsiderHello, hostStore) }
        assertNull(responder3.peer())

        hostStore.forget(companionId.public)
        val responder4 = SessionResponder(hostId, Role.HOST)
        expectSessionFailure { responder4.handleHello(hello, hostStore) }

        val fresh = SessionResponder(hostId, Role.HOST)
        expectSessionFailure { fresh.confirm() }
        expectSessionFailure {
            fresh.handleConfirm(SessionHandshakeMessage.Confirm(1, Role.COMPANION, ByteArray(32)))
        }
    }

    @Test
    fun stateMachineGatesControlAndRequiresPinnedTrust() {
        val peer = KeyPair.generate().public
        val store = InMemoryTrustStore()
        val machine = SessionStateMachine()
        assertEquals(SessionState.DISCONNECTED, machine.state)
        assertFalse(machine.canSendControl())
        machine.beginPairing()
        assertEquals(SessionState.PAIRING, machine.state)
        expectSessionFailure { machine.beginConnect(peer, store) }
        machine.pairingSucceeded(peer)
        assertEquals(SessionState.CONNECTED, machine.state)
        assertTrue(machine.canSendControl())
        machine.connectionLost()
        assertEquals(SessionState.RECONNECTING, machine.state)
        assertFalse(machine.canSendControl())
        expectSessionFailure { machine.beginConnect(peer, store) }
        expectSessionFailure { machine.beginPairing() }

        store.add(TrustedPeer(peer, "Phone", null, 1))
        machine.beginConnect(peer, store)
        assertEquals(SessionState.CONNECTING, machine.state)
        assertEquals(peer, machine.peer)
        machine.connectFailed()
        assertEquals(SessionState.RECONNECTING, machine.state)
        machine.beginConnect(peer, store)
        machine.connected()
        assertTrue(machine.canSendControl())
        machine.connectionLost()
        machine.beginConnect(peer, store)
        machine.connected()
        machine.forgetPeer(peer)
        assertEquals(SessionState.DISCONNECTED, machine.state)
        assertNull(machine.peer)
        assertFalse(machine.canSendControl())

        machine.beginPairing()
        machine.pairingFailed()
        assertEquals(SessionState.DISCONNECTED, machine.state)
        machine.disconnect()
        expectSessionFailure { machine.pairingFailed() }
        expectSessionFailure { machine.connected() }
        expectSessionFailure { machine.connectFailed() }
    }
}

private fun readSeqLe(payload: ByteArray): ULong {
    var value = 0uL
    for (i in 7 downTo 0) {
        value = (value shl 8) or (payload[i].toULong() and 0xFFuL)
    }
    return value
}

