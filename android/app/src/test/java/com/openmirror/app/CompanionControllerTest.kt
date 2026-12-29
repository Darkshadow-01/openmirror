package com.openmirror.app

import com.openmirror.protocol.Endpoint
import com.openmirror.protocol.Frame
import com.openmirror.protocol.FrameKind
import com.openmirror.protocol.InMemoryTrustStore
import com.openmirror.protocol.KeyPair
import com.openmirror.protocol.PairingHost
import com.openmirror.protocol.PairingMessage
import com.openmirror.protocol.PairingPayload
import com.openmirror.protocol.ProtocolException
import com.openmirror.protocol.Role
import com.openmirror.protocol.SessionHandshakeMessage
import com.openmirror.protocol.SessionResponder
import com.openmirror.protocol.TrustStore
import com.openmirror.protocol.TrustedPeer
import com.openmirror.protocol.decodePairingMessage
import com.openmirror.protocol.decodeSessionHandshake
import com.openmirror.protocol.encodePairingMessage
import com.openmirror.protocol.encodeSessionHandshake
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException

private class MemoryIdentityStore : IdentityStore {
    private var stored: ByteArray? = null

    override fun loadPrivateKey(): ByteArray? = stored?.copyOf()

    override fun savePrivateKey(privateKey: ByteArray) {
        stored = privateKey.copyOf()
    }
}

private class FakeConnector(
    private val factory: (String, Int) -> Link,
) : LinkConnector {
    var connectCount = 0
        private set
    var lastAddress: String? = null
        private set
    var lastPort: Int? = null
        private set

    override fun connect(address: String, port: Int, timeoutMs: Long): Link {
        connectCount++
        lastAddress = address
        lastPort = port
        return factory(address, port)
    }
}

private class FakePairingHostLink(
    hostId: KeyPair,
    payload: PairingPayload,
    private val nowUnix: Long,
    private val tamperResponse: Boolean = false,
    private val badConfirm: Boolean = false,
    private val hostConfirms: Boolean = true,
) : Link {
    val host = PairingHost(hostId, payload)
    var closed = false
        private set
    private val inbox = ArrayDeque<Frame>()

    override fun send(frame: Frame) {
        check(!closed) { "link closed" }
        val message = decodePairingMessage(frame.payload)
        when (message) {
            is PairingMessage.Hello -> {
                val response = host.handleHello(message, nowUnix)
                val outgoing = if (tamperResponse) {
                    PairingMessage.Response(
                        response.version,
                        response.role,
                        response.identityPublicKey,
                        response.ephemeralPublicKey,
                        response.tokenProof.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() },
                    )
                } else {
                    response
                }
                inbox.add(Frame(FrameKind.PAIRING, encodePairingMessage(outgoing)))
            }
            is PairingMessage.Confirm -> {
                host.handleConfirm(message)
                if (hostConfirms) {
                    val confirm = host.confirmSas()
                    val outgoing = if (badConfirm) {
                        PairingMessage.Confirm(
                            confirm.version,
                            confirm.role,
                            confirm.sasConfirmed,
                            confirm.confirmMac.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() },
                        )
                    } else {
                        confirm
                    }
                    inbox.add(Frame(FrameKind.PAIRING, encodePairingMessage(outgoing)))
                }
            }
            is PairingMessage.Response -> error("unexpected response from companion")
        }
    }

    override fun receive(timeoutMs: Long): Frame? = inbox.removeFirstOrNull()

    override fun close() {
        closed = true
    }
}

private class FakeSessionHostLink(
    hostId: KeyPair,
    private val hostTrust: TrustStore,
) : Link {
    var closed = false
        private set
    private val responder = SessionResponder(hostId, Role.HOST)
    private val inbox = ArrayDeque<Frame>()

    override fun send(frame: Frame) {
        check(!closed) { "link closed" }
        when (val message = decodeSessionHandshake(frame.payload)) {
            is SessionHandshakeMessage.Hello -> {
                val response = responder.handleHello(message, hostTrust)
                val confirm = responder.confirm()
                inbox.add(Frame(FrameKind.HANDSHAKE, encodeSessionHandshake(response)))
                inbox.add(Frame(FrameKind.HANDSHAKE, encodeSessionHandshake(confirm)))
            }
            is SessionHandshakeMessage.Confirm -> responder.handleConfirm(message)
            is SessionHandshakeMessage.Response -> error("unexpected response from companion")
        }
    }

    override fun receive(timeoutMs: Long): Frame? = inbox.removeFirstOrNull()

    override fun close() {
        closed = true
    }
}

class CompanionControllerTest {
    private val now = 1_700_000_000L
    private val hostId = KeyPair.generate()
    private val payload = PairingPayload.generate("127.0.0.1", 47654, hostId.public, now)

    private fun controller(
        trust: TrustStore = InMemoryTrustStore(),
        identityStore: IdentityStore = MemoryIdentityStore(),
        connector: LinkConnector,
        clock: () -> Long = { now },
        listener: (CompanionState) -> Unit = {},
    ): CompanionController = CompanionController(
        identityManager = IdentityManager(identityStore),
        trustStore = trust,
        connector = connector,
        nowUnix = clock,
        receiveTimeoutMs = 1000,
        listener = listener,
    )

    @Test
    fun pairingSuccessPinsTrustOnlyAfterExplicitConfirm() {
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now) }
        val trust = InMemoryTrustStore()
        val controller = controller(trust = trust, connector = connector)

        controller.pairFromQr(payload.encode())

        val awaiting = controller.state as CompanionState.AwaitingSas
        assertEquals("127.0.0.1", awaiting.hostName)
        assertEquals(6, awaiting.sasDigits.length)
        assertEquals(1, connector.connectCount)
        assertEquals("127.0.0.1", connector.lastAddress)
        assertEquals(47654, connector.lastPort)
        assertTrue("trust must stay empty until confirm", trust.list().isEmpty())

        controller.confirmSas()

        val connected = controller.state as CompanionState.Connected
        assertEquals("127.0.0.1", connected.host.name)
        assertEquals(hostId.public, connected.host.publicKey)
        assertEquals(Endpoint("127.0.0.1", 47654), connected.host.endpoint)
        assertEquals(now, connected.host.pairedAt)
        assertEquals(1, trust.list().size)
        assertEquals(hostId.public, trust.list().single().publicKey)
    }

    @Test
    fun sasDigitsMatchHostForTheSamePayload() {
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now).also { link = it } }
        val controller = controller(connector = connector)
        controller.pairFromQr(payload.encode())
        val awaiting = controller.state as CompanionState.AwaitingSas
        assertEquals(link.host.sasDigits(), awaiting.sasDigits)
        assertEquals(link.host.sas(), awaiting.sasWords)
    }

    @Test
    fun sasRejectionStoresNothingAndClosesLink() {
        val trust = InMemoryTrustStore()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now).also { link = it } }
        val controller = controller(trust = trust, connector = connector)

        controller.pairFromQr(payload.encode())
        assertTrue(controller.state is CompanionState.AwaitingSas)
        controller.rejectSas()

        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(link.closed)
        assertTrue(trust.list().isEmpty())
    }

    @Test
    fun expiredPayloadFailsBeforeConnectingAndStoresNothing() {
        val trust = InMemoryTrustStore()
        val connector = FakeConnector { _, _ -> throw AssertionError("expired payload must not connect") }
        val controller = controller(trust = trust, connector = connector, clock = { payload.expiresAt })

        controller.pairFromQr(payload.encode())

        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("expired", ignoreCase = true))
        assertEquals(0, connector.connectCount)
        assertTrue(trust.list().isEmpty())
    }

    @Test
    fun tamperedHostResponseFailsAndStoresNothing() {
        val trust = InMemoryTrustStore()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now, tamperResponse = true).also { link = it }
        }
        val controller = controller(trust = trust, connector = connector)

        controller.pairFromQr(payload.encode())

        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(link.closed)
        assertTrue(trust.list().isEmpty())
    }

    @Test
    fun hostRejectedConfirmFailsAndStoresNothing() {
        val trust = InMemoryTrustStore()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now, badConfirm = true).also { link = it }
        }
        val controller = controller(trust = trust, connector = connector)

        controller.pairFromQr(payload.encode())
        controller.confirmSas()

        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(link.closed)
        assertTrue(trust.list().isEmpty())
    }

    @Test
    fun missingHostConfirmFailsAndStoresNothing() {
        val trust = InMemoryTrustStore()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now, hostConfirms = false).also { link = it }
        }
        val controller = controller(trust = trust, connector = connector)

        controller.pairFromQr(payload.encode())
        controller.confirmSas()

        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(link.closed)
        assertTrue(trust.list().isEmpty())
    }

    @Test
    fun reconnectAndAutoReconnectUsePinnedTrustWithoutQr() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        var links = mutableListOf<FakeSessionHostLink>()
        val connector = FakeConnector { _, _ ->
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        val controller = controller(trust = trust, identityStore = identityStore, connector = connector)

        controller.reconnect(trust.list().single())

        val connected = controller.state as CompanionState.Connected
        assertEquals("Office Desktop", connected.host.name)
        assertEquals(hostId.public, connected.host.publicKey)
        assertEquals(Endpoint("127.0.0.1", 5000), connected.host.endpoint)
        assertEquals(1, connector.connectCount)

        controller.endSession()
        assertTrue(controller.state is CompanionState.Pairing)
        assertTrue(links.single().closed)

        controller.autoReconnect()
        val autoConnected = controller.state as CompanionState.Connected
        assertEquals(hostId.public, autoConnected.host.publicKey)
        assertEquals(2, connector.connectCount)
    }

    @Test
    fun manualReconnectFailureShowsErrorAndKeepsTrust() {
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        val connector = FakeConnector { _, _ -> throw IOException("connection refused") }
        val controller = controller(trust = trust, connector = connector)

        controller.reconnect(trust.list().single())

        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("Could not reconnect"))
        assertEquals(1, trust.list().size)

        controller.retry()
        assertTrue(controller.state is CompanionState.Pairing)
    }

    @Test
    fun autoReconnectFailureReturnsToPairingQuietly() {
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        val connector = FakeConnector { _, _ -> throw IOException("connection refused") }
        val controller = controller(trust = trust, connector = connector)

        controller.autoReconnect()

        assertTrue(controller.state is CompanionState.Pairing)
        assertEquals(1, trust.list().size)
    }

    @Test
    fun endSessionClosesLinkKeepsTrustAndReturnsToPairing() {
        val trust = InMemoryTrustStore()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now).also { link = it } }
        val controller = controller(trust = trust, connector = connector)

        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)
        assertFalse(link.closed)

        controller.endSession()

        assertTrue(controller.state is CompanionState.Pairing)
        assertTrue(link.closed)
        assertEquals(1, trust.list().size)
        assertEquals(1, controller.trustedHosts().size)
    }

    @Test
    fun forgetTrustEndsSessionAndRemovesHost() {
        val trust = InMemoryTrustStore()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now).also { link = it } }
        val controller = controller(trust = trust, connector = connector)

        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        controller.forgetHost(hostId.public)

        assertTrue(controller.state is CompanionState.Pairing)
        assertTrue(link.closed)
        assertTrue(trust.list().isEmpty())
        assertTrue(controller.trustedHosts().isEmpty())
    }

    @Test
    fun pairingRejectsWrongHostIdentityInResponse() {
        val otherHost = KeyPair.generate()
        val trust = InMemoryTrustStore()
        val connector = FakeConnector { _, _ -> FakePairingHostLink(otherHost, payload, now) }
        val controller = controller(trust = trust, connector = connector)

        controller.pairFromQr(payload.encode())

        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(trust.list().isEmpty())
    }
}
