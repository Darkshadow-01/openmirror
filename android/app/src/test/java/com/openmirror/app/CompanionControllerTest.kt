package com.openmirror.app

import com.openmirror.protocol.ControlEvent
import com.openmirror.protocol.EncryptedSession
import com.openmirror.protocol.Endpoint
import com.openmirror.protocol.Frame
import com.openmirror.protocol.FrameKind
import com.openmirror.protocol.InMemoryTrustStore
import com.openmirror.protocol.KeyPair
import com.openmirror.protocol.NotificationPayload
import com.openmirror.protocol.PairingHost
import com.openmirror.protocol.PairingMessage
import com.openmirror.protocol.PairingPayload
import com.openmirror.protocol.PublicKey
import com.openmirror.protocol.ProtocolException
import com.openmirror.protocol.Role
import com.openmirror.protocol.SessionHandshakeMessage
import com.openmirror.protocol.SessionResponder
import com.openmirror.protocol.TrustStore
import com.openmirror.protocol.TrustedPeer
import com.openmirror.protocol.VideoCapability
import com.openmirror.protocol.VideoPacket
import com.openmirror.protocol.VideoFeedback
import com.openmirror.protocol.VideoPacketType
import com.openmirror.protocol.decodeNotification
import com.openmirror.protocol.decodePairingMessage
import com.openmirror.protocol.decodeSessionHandshake
import com.openmirror.protocol.decodeVideoCapability
import com.openmirror.protocol.decodeVideoPacket
import com.openmirror.protocol.encodeControl
import com.openmirror.protocol.encodePairingMessage
import com.openmirror.protocol.encodeSessionHandshake
import com.openmirror.protocol.encodeVideoCapability
import com.openmirror.protocol.encodeVideoFeedback
import com.openmirror.protocol.encodeTrustRevoke
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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

private class FailingRemoveTrustStore(
    private val delegate: TrustStore = InMemoryTrustStore(),
) : TrustStore by delegate {
    override fun remove(publicKey: PublicKey): Boolean {
        throw IOException("trust store write failed")
    }
}

private class FailingAddTrustStore(
    private val delegate: TrustStore = InMemoryTrustStore(),
) : TrustStore by delegate {
    override fun add(peer: TrustedPeer) {
        throw IOException("trust store write failed")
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
    payload: PairingPayload?,
    private val nowUnix: Long,
    private val tamperResponse: Boolean = false,
    private val badConfirm: Boolean = false,
    private val hostConfirms: Boolean = true,
    private val sendCapability: Boolean = true,
    private val capability: VideoCapability = VideoCapability.HOST_H264_V1,
    private val failVideoSend: Boolean = false,
    private val preCapabilityControl: ControlEvent? = null,
) : Link {
    val host = if (payload == null) PairingHost(hostId) else PairingHost(hostId, payload)
    var closed = false
        private set
    var lastHelloDeviceName: String? = null
        private set
    val receivedVideoFrames = mutableListOf<Frame>()
    val receivedRevokes = mutableListOf<ByteArray>()
    val receivedNotifications = mutableListOf<NotificationPayload>()
    private var hostSession: EncryptedSession? = null
    private val inbox = ArrayDeque<Frame>()

    fun openFromCompanion(frame: Frame): Frame =
        hostSession?.open(frame) ?: error("no host session")

    override fun send(frame: Frame) {
        check(!closed) { "link closed" }
        if (frame.kind == FrameKind.VIDEO) {
            if (failVideoSend) throw IOException("link closed")
            receivedVideoFrames.add(frame)
            return
        }
        if (frame.kind == FrameKind.TRUST_REVOKE) {
            val opened = openFromCompanion(frame)
            assertEquals(FrameKind.TRUST_REVOKE, opened.kind)
            receivedRevokes.add(opened.payload)
            return
        }
        if (frame.kind == FrameKind.NOTIFICATION) {
            val opened = openFromCompanion(frame)
            assertEquals(FrameKind.NOTIFICATION, opened.kind)
            receivedNotifications.add(decodeNotification(opened.payload))
            return
        }
        val message = decodePairingMessage(frame.payload)
        when (message) {
            is PairingMessage.Hello -> {
                lastHelloDeviceName = message.deviceName
                val response = host.handleHello(message, nowUnix)
                val outgoing = if (tamperResponse) {
                    PairingMessage.Response(
                        response.version,
                        response.role,
                        response.identityPublicKey,
                        response.ephemeralPublicKey,
                        response.tokenProof!!.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() },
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
                    if (sendCapability && host.isComplete()) {
                        val session = EncryptedSession(host.sessionKeys(), Role.HOST)
                        hostSession = session
                        preCapabilityControl?.let {
                            inbox.add(
                                session.seal(
                                    Frame(FrameKind.CONTROL, encodeControl(it)),
                                ),
                            )
                        }
                        inbox.add(
                            session.seal(
                                Frame(
                                    FrameKind.CAPABILITY,
                                    encodeVideoCapability(capability),
                                ),
                            ),
                        )
                    }
                }
            }
            is PairingMessage.Response -> error("unexpected response from companion")
        }
    }

    fun sendHostControl(event: ControlEvent) {
        val session = hostSession ?: error("no host session")
        inbox.add(session.seal(Frame(FrameKind.CONTROL, encodeControl(event))))
    }

    fun sendHostFeedback(feedback: VideoFeedback) {
        val session = hostSession ?: error("no host session")
        inbox.add(
            session.seal(Frame(FrameKind.VIDEO_FEEDBACK, encodeVideoFeedback(feedback))),
        )
    }

    fun sendHostRevoke() {
        val session = hostSession ?: error("no host session")
        inbox.add(session.seal(Frame(FrameKind.TRUST_REVOKE, encodeTrustRevoke())))
    }

    override fun receive(timeoutMs: Long): Frame? = inbox.removeFirstOrNull()

    override fun close() {
        closed = true
    }
}

private class FakeSessionHostLink(
    hostId: KeyPair,
    private val hostTrust: TrustStore,
    private val sendCapability: Boolean = true,
    private val failVideoSend: Boolean = false,
) : Link {
    var closed = false
        private set
    var lastHelloDeviceName: String? = null
        private set
    val receivedVideoFrames = mutableListOf<Frame>()
    val receivedRevokes = mutableListOf<ByteArray>()
    val receivedNotifications = mutableListOf<NotificationPayload>()
    private val responder = SessionResponder(hostId, Role.HOST)
    private var hostSession: EncryptedSession? = null
    private val inbox = ArrayDeque<Frame>()

    fun openFromCompanion(frame: Frame): Frame =
        hostSession?.open(frame) ?: error("no host session")

    override fun send(frame: Frame) {
        check(!closed) { "link closed" }
        if (frame.kind == FrameKind.VIDEO) {
            if (failVideoSend) throw IOException("link closed")
            receivedVideoFrames.add(frame)
            return
        }
        if (frame.kind == FrameKind.TRUST_REVOKE) {
            val opened = openFromCompanion(frame)
            assertEquals(FrameKind.TRUST_REVOKE, opened.kind)
            receivedRevokes.add(opened.payload)
            return
        }
        if (frame.kind == FrameKind.NOTIFICATION) {
            val opened = openFromCompanion(frame)
            assertEquals(FrameKind.NOTIFICATION, opened.kind)
            receivedNotifications.add(decodeNotification(opened.payload))
            return
        }
        when (val message = decodeSessionHandshake(frame.payload)) {
            is SessionHandshakeMessage.Hello -> {
                lastHelloDeviceName = message.deviceName
                val response = responder.handleHello(message, hostTrust)
                val confirm = responder.confirm()
                inbox.add(Frame(FrameKind.HANDSHAKE, encodeSessionHandshake(response)))
                inbox.add(Frame(FrameKind.HANDSHAKE, encodeSessionHandshake(confirm)))
            }
            is SessionHandshakeMessage.Confirm -> {
                responder.handleConfirm(message)
                if (sendCapability && responder.isComplete()) {
                    val session = EncryptedSession(responder.sessionKeys(), Role.HOST)
                    hostSession = session
                    inbox.add(
                        session.seal(
                            Frame(
                                FrameKind.CAPABILITY,
                                encodeVideoCapability(VideoCapability.HOST_H264_V1),
                            ),
                        ),
                    )
                }
            }
            is SessionHandshakeMessage.Response -> error("unexpected response from companion")
        }
    }

    fun sendHostControl(event: ControlEvent) {
        inbox.add(sealHostControl(event))
    }

    fun sealHostControl(event: ControlEvent): Frame {
        val session = hostSession ?: error("no host session")
        return session.seal(Frame(FrameKind.CONTROL, encodeControl(event)))
    }

    fun sealHostFrame(kind: FrameKind, payload: ByteArray = byteArrayOf()): Frame {
        val session = hostSession ?: error("no host session")
        return session.seal(Frame(kind, payload))
    }

    fun sendHostFeedback(feedback: VideoFeedback) {
        val session = hostSession ?: error("no host session")
        inbox.add(
            session.seal(Frame(FrameKind.VIDEO_FEEDBACK, encodeVideoFeedback(feedback))),
        )
    }

    fun sendHostRevoke() {
        val session = hostSession ?: error("no host session")
        inbox.add(session.seal(Frame(FrameKind.TRUST_REVOKE, encodeTrustRevoke())))
    }

    override fun receive(timeoutMs: Long): Frame? {
        if (closed) throw IOException("link closed")
        return inbox.removeFirstOrNull()
    }

    fun disconnect() {
        closed = true
    }

    fun injectRawFrame(frame: Frame) {
        inbox.add(frame)
    }

    override fun close() {
        closed = true
    }
}

private object DefaultTestScheduler {
    fun schedule(delayMs: Long, task: () -> Unit) {
        // Existing tests rely on immediate backoff-free behavior; retries are driven explicitly.
        Unit
    }
}

class CompanionControllerTest {
    private val now = 1_700_000_000L
    private val hostId = KeyPair.generate()
    private val payload = PairingPayload.generate("127.0.0.1", 47654, hostId.public, now)

    private class RecordingScheduler {
        val tasks = mutableListOf<Pair<Long, () -> Unit>>()

        fun schedule(delayMs: Long, task: () -> Unit) {
            tasks.add(delayMs to task)
        }
    }

    private fun controller(
        trust: TrustStore = InMemoryTrustStore(),
        identityStore: IdentityStore = MemoryIdentityStore(),
        connector: LinkConnector,
        clock: () -> Long = { now },
        listener: (CompanionState) -> Unit = {},
        deviceName: String? = null,
        videoCapture: VideoCaptureControl = NoVideoCapture,
        controlInjector: ControlInjector = NoControlInjector,
        nowMillis: () -> Long = { System.currentTimeMillis() },
        reconnectJitterPercent: () -> Int = { 0 },
        reconnectScheduler: (Long, () -> Unit) -> Unit = { delay, task ->
            DefaultTestScheduler.schedule(delay, task)
        },
        onSessionEnded: () -> Unit = {},
    ): CompanionController = CompanionController(
        identityManager = IdentityManager(identityStore),
        trustStore = trust,
        connector = connector,
        nowUnix = clock,
        receiveTimeoutMs = 1000,
        listener = listener,
        deviceName = deviceName,
        videoCapture = videoCapture,
        controlInjector = controlInjector,
        controlReceiveTimeoutMs = 50,
        nowMillis = nowMillis,
        reconnectJitterPercent = reconnectJitterPercent,
        reconnectScheduler = reconnectScheduler,
        onSessionEnded = onSessionEnded,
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

        controller.retry()
        assertTrue(controller.state is CompanionState.Pairing)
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
    fun payloadExpiringBeforeSasConfirmFailsHonestlyAndStoresNothing() {
        val trust = InMemoryTrustStore()
        var clock = now
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now).also { link = it }
        }
        val controller = controller(trust = trust, connector = connector, clock = { clock })

        controller.pairFromQr(payload.encode())
        assertTrue(controller.state is CompanionState.AwaitingSas)
        clock = payload.expiresAt
        controller.confirmSas()

        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("expired", ignoreCase = true))
        assertTrue(link.closed)
        assertTrue(trust.list().isEmpty())
    }

    @Test
    fun pairingTrustWriteFailureFailsHonestlyWithoutConnectedStateOrCapture() {
        val trust = FailingAddTrustStore()
        val capture = RecordingCapture()
        val states = mutableListOf<CompanionState>()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now).also { link = it }
        }
        val controller = controller(
            trust = trust,
            connector = connector,
            listener = { states.add(it) },
            videoCapture = capture,
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()

        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("trust store write failed"))
        assertTrue(link.closed)
        assertTrue(trust.list().isEmpty())
        assertEquals(0, capture.starts)
        assertFalse(states.any { it is CompanionState.Connected })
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
    fun endSessionClosesLinkStopsCaptureControlKeepsTrustAndReturnsToPairing() {
        val trust = InMemoryTrustStore()
        val capture = RecordingCapture()
        val injector = RecordingInjector()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now).also { link = it } }
        val controller = controller(
            trust = trust,
            connector = connector,
            videoCapture = capture,
            controlInjector = injector,
        )

        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)
        assertFalse(link.closed)
        assertEquals(1, capture.starts)

        controller.endSession()

        assertTrue(controller.state is CompanionState.Pairing)
        assertTrue(link.closed)
        assertEquals(1, capture.stops)
        assertTrue(injector.cancels >= 1)
        assertEquals(1, trust.list().size)
        assertEquals(1, controller.trustedHosts().size)
    }

    @Test
    fun forgetTrustSendsEncryptedRevokeStopsCaptureAndRemovesHost() {
        val trust = InMemoryTrustStore()
        val capture = RecordingCapture()
        val injector = RecordingInjector()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now).also { link = it } }
        val controller = controller(
            trust = trust,
            connector = connector,
            videoCapture = capture,
            controlInjector = injector,
        )

        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertEquals(1, capture.starts)
        controller.forgetHost(hostId.public)

        assertTrue(controller.state is CompanionState.Pairing)
        assertTrue(link.closed)
        assertEquals(1, link.receivedRevokes.size)
        assertArrayEquals(encodeTrustRevoke(), link.receivedRevokes.single())
        assertEquals(1, capture.stops)
        assertTrue(injector.cancels >= 1)
        assertTrue(trust.list().isEmpty())
        assertTrue(controller.trustedHosts().isEmpty())
    }

    @Test
    fun receivingTrustRevokeForgetsHostStopsCaptureControlAndRejectsReconnect() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        val capture = RecordingCapture()
        val injector = RecordingInjector()
        val links = mutableListOf<FakeSessionHostLink>()
        val connector = FakeConnector { _, _ ->
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
            videoCapture = capture,
            controlInjector = injector,
        )
        controller.reconnect(trust.list().single())
        assertTrue(controller.state is CompanionState.Connected)
        val link = links.single()
        link.sendHostControl(ControlEvent.VolumeUp)
        awaitUntil { injector.events.size == 1 }
        val cancelsBeforeRevoke = injector.cancels

        link.sendHostRevoke()
        awaitUntil { controller.state is CompanionState.Pairing }
        Thread.sleep(60)

        assertTrue(trust.list().isEmpty())
        assertTrue(controller.trustedHosts().isEmpty())
        assertTrue(link.closed)
        assertEquals(1, capture.stops)
        assertTrue(injector.cancels > cancelsBeforeRevoke)
        assertNull(controller.nextRetryDelayMs())
        assertEquals(0, controller.reconnectAttempts())
        controller.autoReconnect()
        assertEquals(1, connector.connectCount)
        assertTrue(controller.state is CompanionState.Pairing)
    }

    @Test
    fun malformedTrustRevokeFailsHonestlyAndKeepsTrust() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        val capture = RecordingCapture()
        val injector = RecordingInjector()
        val links = mutableListOf<FakeSessionHostLink>()
        val connector = FakeConnector { _, _ ->
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
            videoCapture = capture,
            controlInjector = injector,
        )
        controller.reconnect(trust.list().single())
        assertTrue(controller.state is CompanionState.Connected)
        val link = links.single()
        val cancelsBefore = injector.cancels
        link.injectRawFrame(link.sealHostFrame(FrameKind.TRUST_REVOKE, byteArrayOf(2)))
        awaitUntil { controller.state is CompanionState.Failed }
        Thread.sleep(60)

        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("unsupported protocol version"))
        assertEquals(1, trust.list().size)
        assertEquals(hostId.public, trust.list().single().publicKey)
        assertTrue(link.closed)
        assertEquals(1, capture.stops)
        assertTrue(injector.cancels > cancelsBefore)
    }

    @Test
    fun forgetTrustPersistenceFailureKeepsSessionTrustCaptureAndControl() {
        val trust = FailingRemoveTrustStore()
        val capture = RecordingCapture()
        val injector = RecordingInjector()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now).also { link = it }
        }
        val controller = controller(
            trust = trust,
            connector = connector,
            videoCapture = capture,
            controlInjector = injector,
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, capture.starts)

        val result = controller.forgetHost(hostId.public)

        assertTrue(result.isFailure)
        assertTrue(result.exceptionOrNull()?.message?.contains("trust store write failed") == true)
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, trust.list().size)
        assertEquals(hostId.public, trust.list().single().publicKey)
        assertFalse(link.closed)
        assertEquals(0, capture.stops)
        assertTrue(link.receivedRevokes.isEmpty())
        link.sendHostControl(ControlEvent.VolumeUp)
        awaitUntil { injector.events.size == 1 }
    }

    @Test
    fun receivedTrustRevokePersistenceFailureEndsSessionHonestlyWithoutKillingControlThread() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = FailingRemoveTrustStore(
            InMemoryTrustStore().apply {
                add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
            },
        )
        val capture = RecordingCapture()
        val injector = RecordingInjector()
        val links = mutableListOf<FakeSessionHostLink>()
        val connector = FakeConnector { _, _ ->
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        val states = java.util.Collections.synchronizedList(mutableListOf<CompanionState>())
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
            listener = { states.add(it) },
            videoCapture = capture,
            controlInjector = injector,
        )
        controller.reconnect(trust.list().single())
        assertTrue(controller.state is CompanionState.Connected)
        val link = links.single()
        link.sendHostControl(ControlEvent.VolumeUp)
        awaitUntil { injector.events.size == 1 }
        val cancelsBeforeRevoke = injector.cancels

        link.sendHostRevoke()
        awaitUntil { controller.state is CompanionState.Failed }
        Thread.sleep(60)

        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("trust store write failed"))
        assertEquals(1, trust.list().size)
        assertEquals(hostId.public, trust.list().single().publicKey)
        assertTrue(link.closed)
        assertEquals(1, capture.stops)
        assertTrue(injector.cancels > cancelsBeforeRevoke)
        assertEquals(1, states.count { it is CompanionState.Connected })
        assertTrue(states.last() is CompanionState.Failed)
    }

    @Test
    fun sessionEndRestoresRotationOnEndForgetAndShutdown() {
        var cleanups = 0
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now) }
        val controller = controller(
            connector = connector,
            onSessionEnded = { cleanups++ },
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)

        controller.endSession()
        assertEquals(1, cleanups)

        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        controller.forgetHost(hostId.public)
        assertEquals(2, cleanups)

        controller.shutdown()
        assertEquals(3, cleanups)
    }

    @Test
    fun sessionLossAndUsbDetachRestoreRotation() {
        var cleanups = 0
        val lossLink = FakePairingHostLink(hostId, payload, now, failVideoSend = true)
        val lossController = controller(
            connector = FakeConnector { _, _ -> lossLink },
            onSessionEnded = { cleanups++ },
        )
        lossController.pairFromQr(payload.encode())
        lossController.confirmSas()
        assertTrue(lossController.state is CompanionState.Connected)
        lossController.sendVideoPacket(sampleVideoPacket(1))
        assertTrue(lossController.state is CompanionState.Failed)
        assertEquals(1, cleanups)

        val usbLink = FakePairingHostLink(hostId, null, now)
        val usbController = controller(
            connector = FakeConnector { _, _ -> throw AssertionError("USB must not open TCP") },
            onSessionEnded = { cleanups++ },
        )
        usbController.onUsbAttached(usbLink)
        usbController.confirmSas()
        assertTrue(usbController.state is CompanionState.Connected)
        usbController.onUsbDetached()
        assertTrue(usbController.state is CompanionState.Pairing)
        assertEquals(2, cleanups)
    }

    @Test
    fun rotateControlRotatesDeviceAndSessionEndRestoresPriorSettings() {
        var canWrite = true
        var autoRotateSetting = true
        var userRotationSetting = 0
        var displayRotationSetting = 0
        val writes = mutableListOf<Pair<Boolean, Int>>()
        val settings = object : RotationSettings {
            override fun current() = RotationSettingsSnapshot(
                canWrite = canWrite,
                autoRotate = autoRotateSetting,
                userRotation = userRotationSetting,
                displayRotation = displayRotationSetting,
            )

            override fun write(autoRotate: Boolean, userRotation: Int): Boolean {
                writes.add(autoRotate to userRotation)
                if (!canWrite) return false
                autoRotateSetting = autoRotate
                userRotationSetting = userRotation
                displayRotationSetting = userRotation
                return true
            }
        }
        val rotation = RotationController(settings)
        val injector = object : ControlInjector {
            override fun inject(event: ControlEvent) {
                if (event is ControlEvent.Rotate) rotation.rotateClockwise(event.degrees)
            }

            override fun cancel() = Unit
        }
        lateinit var link: FakePairingHostLink
        val controller = controller(
            connector = FakeConnector { _, _ ->
                FakePairingHostLink(hostId, payload, now).also { link = it }
            },
            controlInjector = injector,
            onSessionEnded = { rotation.restoreAutoRotate() },
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)

        link.sendHostControl(ControlEvent.Rotate(90))
        awaitUntil { writes.size == 1 }
        assertEquals(listOf(false to 1), writes)
        assertEquals(1, userRotationSetting)
        assertFalse(autoRotateSetting)

        canWrite = false
        controller.endSession()
        assertEquals(1, userRotationSetting)
        assertFalse(autoRotateSetting)

        canWrite = true
        controller.shutdown()
        assertEquals(listOf(false to 1, true to 0), writes)
        assertTrue(autoRotateSetting)
        assertEquals(0, userRotationSetting)
    }

    @Test
    fun rotateControlWithoutWriteSettingsPermissionLeavesRotationUnchanged() {
        var writes = 0
        val settings = object : RotationSettings {
            override fun current() = RotationSettingsSnapshot(
                canWrite = false,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            )

            override fun write(autoRotate: Boolean, userRotation: Int): Boolean {
                writes++
                return true
            }
        }
        val rotation = RotationController(settings)
        var result: RotationResult? = null
        val injector = object : ControlInjector {
            override fun inject(event: ControlEvent) {
                if (event is ControlEvent.Rotate) result = rotation.rotateClockwise(event.degrees)
            }

            override fun cancel() = Unit
        }
        lateinit var link: FakePairingHostLink
        val controller = controller(
            connector = FakeConnector { _, _ ->
                FakePairingHostLink(hostId, payload, now).also { link = it }
            },
            controlInjector = injector,
            onSessionEnded = { rotation.restoreAutoRotate() },
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)

        link.sendHostControl(ControlEvent.Rotate(90))
        awaitUntil { result != null }
        assertEquals(RotationResult.NotPermitted, result)
        assertEquals(0, writes)

        controller.endSession()
        assertEquals(0, writes)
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


    @Test
    fun usbPairingShowsSasPinsTrustWithoutEndpointAndNeverUsesTcpConnector() {
        val trust = InMemoryTrustStore()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            throw AssertionError("USB pairing must not open a TCP connection")
        }
        val controller = controller(trust = trust, connector = connector)
        link = FakePairingHostLink(hostId, null, now)

        controller.onUsbAttached(link)

        val awaiting = controller.state as CompanionState.AwaitingSas
        assertEquals("Desktop", awaiting.hostName)
        assertEquals(link.host.sasDigits(), awaiting.sasDigits)
        assertEquals(link.host.sas(), awaiting.sasWords)
        assertTrue("trust must stay empty until confirm", trust.list().isEmpty())
        assertEquals(0, connector.connectCount)

        controller.confirmSas()

        val connected = controller.state as CompanionState.Connected
        assertEquals("Desktop", connected.host.name)
        assertEquals(hostId.public, connected.host.publicKey)
        assertNull(connected.host.endpoint)
        assertEquals(1, trust.list().size)
        assertNull(trust.list().single().endpoint)
        assertEquals(hostId.public, trust.list().single().publicKey)
    }

    @Test
    fun trustedUsbHostReconnectsAutomaticallyOnAttachAndAfterReplug() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Desktop", null, now))
        }
        val connector = FakeConnector { _, _ ->
            throw AssertionError("USB reconnect must not open a TCP connection")
        }
        val controller = controller(trust = trust, identityStore = identityStore, connector = connector)
        val first = FakeSessionHostLink(hostId, hostTrust)

        controller.onUsbAttached(first)

        val connected = controller.state as CompanionState.Connected
        assertEquals(hostId.public, connected.host.publicKey)
        assertEquals("Desktop", connected.host.name)
        assertNull(connected.host.endpoint)
        assertEquals(1, trust.list().size)

        controller.onUsbDetached()
        assertTrue(controller.state is CompanionState.Pairing)
        assertTrue(first.closed)
        assertEquals(1, trust.list().size)

        val second = FakeSessionHostLink(hostId, hostTrust)
        controller.onUsbAttached(second)
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, trust.list().size)
        assertEquals(0, connector.connectCount)
    }

    @Test
    fun usbDetachDuringPairingFailsCleanlyAndKeepsNoTrust() {
        val trust = InMemoryTrustStore()
        val connector = FakeConnector { _, _ -> throw AssertionError("no TCP") }
        val controller = controller(trust = trust, connector = connector)
        val link = FakePairingHostLink(hostId, null, now)

        controller.onUsbAttached(link)
        assertTrue(controller.state is CompanionState.AwaitingSas)
        controller.onUsbDetached()

        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(trust.list().isEmpty())
    }

    private class RecordingCapture : VideoCaptureControl {
        var starts = 0
            private set
        var stops = 0
            private set
        val feedbacks = java.util.Collections.synchronizedList(mutableListOf<VideoFeedback>())

        override fun start() {
            starts++
        }

        override fun stop() {
            stops++
        }

        override fun onFeedback(feedback: VideoFeedback) {
            feedbacks.add(feedback)
        }
    }

    private fun sampleVideoPacket(sequence: Long, keyframe: Boolean = true) = VideoPacket(
        type = if (keyframe) VideoPacketType.FRAME else VideoPacketType.CONFIG,
        keyframe = keyframe,
        rotationQuarterTurns = 0,
        width = 720,
        height = 1280,
        sequence = sequence,
        timestampUs = sequence * 16_666L,
        data = byteArrayOf(0, 0, 0, 1, 0x65, 0x01),
    )

    @Test
    fun pairingNegotiatesVideoCapabilityStartsCaptureAndSendsEncryptedFrames() {
        lateinit var link: FakePairingHostLink
        val capture = RecordingCapture()
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now).also { link = it }
        }
        val controller = controller(
            connector = connector,
            deviceName = "Pixel Test",
            videoCapture = capture,
        )
        controller.pairFromQr(payload.encode())
        assertEquals("Pixel Test", link.lastHelloDeviceName)
        assertEquals(0, capture.starts)
        // Video is dropped before the session has negotiated capability.
        controller.sendVideoPacket(sampleVideoPacket(1))
        assertTrue(link.receivedVideoFrames.isEmpty())

        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, capture.starts)

        val packet = sampleVideoPacket(2)
        controller.sendVideoPacket(packet)
        assertEquals(1, link.receivedVideoFrames.size)
        val opened = link.openFromCompanion(link.receivedVideoFrames.single())
        assertEquals(FrameKind.VIDEO, opened.kind)
        assertEquals(packet, decodeVideoPacket(opened.payload))

        controller.endSession()
        assertTrue(controller.state is CompanionState.Pairing)
        assertEquals(1, capture.stops)
        controller.sendVideoPacket(sampleVideoPacket(3))
        assertEquals(1, link.receivedVideoFrames.size)
    }

    @Test
    fun reconnectNegotiatesCapabilityAndStartsCapture() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        var links = mutableListOf<FakeSessionHostLink>()
        val capture = RecordingCapture()
        val connector = FakeConnector { _, _ ->
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
            deviceName = "Pixel Reconnect",
            videoCapture = capture,
        )
        controller.reconnect(trust.list().single())
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals("Pixel Reconnect", links.single().lastHelloDeviceName)
        assertEquals(1, capture.starts)

        val packet = sampleVideoPacket(10)
        controller.sendVideoPacket(packet)
        val opened = links.single().openFromCompanion(links.single().receivedVideoFrames.single())
        assertEquals(packet, decodeVideoPacket(opened.payload))

        controller.endSession()
        assertEquals(1, capture.stops)
        controller.autoReconnect()
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(2, capture.starts)
    }

    @Test
    fun missingOrUnsupportedCapabilityFailsWithoutPinningTrustOrStartingCapture() {
        val trust = InMemoryTrustStore()
        val capture = RecordingCapture()
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now, sendCapability = false)
        }
        val controller = controller(
            trust = trust,
            connector = connector,
            videoCapture = capture,
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(trust.list().isEmpty())
        assertEquals(0, capture.starts)
    }

    @Test
    fun unsupportedCapabilityFailsWithoutStartingCapture() {
        val trust = InMemoryTrustStore()
        val capture = RecordingCapture()
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(
                hostId,
                payload,
                now,
                capability = VideoCapability(1, listOf("h264"), listOf("high")),
            )
        }
        val controller = controller(trust = trust, connector = connector, videoCapture = capture)
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("H.264"))
        assertTrue(trust.list().isEmpty())
        assertEquals(0, capture.starts)
    }

    @Test
    fun captureFailureStopsCaptureShowsErrorAndKeepsTrustForRetry() {
        val trust = InMemoryTrustStore()
        val capture = RecordingCapture()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now).also { link = it }
        }
        val controller = controller(trust = trust, connector = connector, videoCapture = capture)
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertEquals(1, capture.starts)

        controller.captureFailed("Screen capture permission is required.")
        val failed = controller.state as CompanionState.Failed
        assertEquals("Screen capture permission is required.", failed.message)
        assertTrue(link.closed)
        assertEquals(1, capture.stops)
        assertEquals(1, trust.list().size)

        controller.retry()
        assertTrue(controller.state is CompanionState.Pairing)
    }

    @Test
    fun failedVideoSendEndsSessionAndStopsCapture() {
        val trust = InMemoryTrustStore()
        val capture = RecordingCapture()
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now, failVideoSend = true)
        }
        val controller = controller(trust = trust, connector = connector, videoCapture = capture)
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        controller.sendVideoPacket(sampleVideoPacket(1))
        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("Mirror Session lost"))
        assertEquals(1, capture.stops)
        assertEquals(1, trust.list().size)
    }

    private class RecordingInjector : ControlInjector {
        val events = java.util.Collections.synchronizedList(mutableListOf<ControlEvent>())
        var cancels = 0
            private set

        override fun inject(event: ControlEvent) {
            events.add(event)
        }

        override fun cancel() {
            synchronized(this) { cancels++ }
        }
    }

    private fun awaitUntil(timeoutMs: Long = 2_000, condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (condition()) return
            Thread.sleep(10)
        }
        assertTrue("condition not met within ${timeoutMs}ms", condition())
    }

    @Test
    fun connectedCompanionInjectsAuthenticatedControlAndCancelsOnEndSession() {
        val trust = InMemoryTrustStore()
        val injector = RecordingInjector()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now).also { link = it }
        }
        val controller = controller(
            trust = trust,
            connector = connector,
            controlInjector = injector,
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)

        val events = listOf(
            ControlEvent.Touch(com.openmirror.protocol.TouchEvent(0, com.openmirror.protocol.TouchAction.DOWN, 0.25f, 0.75f)),
            ControlEvent.Scroll(com.openmirror.protocol.ScrollEvent(0.5f, 0.5f, 0.0f, 0.25f)),
            ControlEvent.Key(com.openmirror.protocol.KeyEvent(29, com.openmirror.protocol.KeyAction.DOWN, "a", 0)),
            ControlEvent.Key(com.openmirror.protocol.KeyEvent(29, com.openmirror.protocol.KeyAction.UP, "a", 0)),
            ControlEvent.Key(com.openmirror.protocol.KeyEvent(66, com.openmirror.protocol.KeyAction.DOWN, null, 0)),
            ControlEvent.Key(com.openmirror.protocol.KeyEvent(29, com.openmirror.protocol.KeyAction.DOWN, null, 2)),
            ControlEvent.Nav(com.openmirror.protocol.NavAction.HOME),
            ControlEvent.Rotate(90),
            ControlEvent.VolumeUp,
            ControlEvent.VolumeDown,
        )
        events.forEach { link.sendHostControl(it) }
        awaitUntil { injector.events.size == events.size }
        assertEquals(events, injector.events.toList())

        controller.endSession()
        assertTrue(controller.state is CompanionState.Pairing)
        assertEquals(1, injector.cancels)
        link.sendHostControl(ControlEvent.VolumeUp)
        Thread.sleep(100)
        assertEquals(events.size, injector.events.size)
    }

    @Test
    fun controlIsNotInjectedWithoutTrustedConnectedSession() {
        val trust = InMemoryTrustStore()
        val injector = RecordingInjector()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(
                hostId,
                payload,
                now,
                preCapabilityControl = ControlEvent.Nav(com.openmirror.protocol.NavAction.HOME),
            ).also { link = it }
        }
        val controller = controller(
            trust = trust,
            connector = connector,
            controlInjector = injector,
        )
        controller.pairFromQr(payload.encode())
        assertTrue(controller.state is CompanionState.AwaitingSas)
        // A control frame before the capability/completion is rejected, never injected.
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(injector.events.isEmpty())
        assertEquals(1, injector.cancels)
        assertTrue(trust.list().isEmpty())
    }

    @Test
    fun sendVideoPacketPreservesRotationMetadata() {
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now).also { link = it }
        }
        val controller = controller(connector = connector)
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        val rotated = VideoPacket(
            type = VideoPacketType.FRAME,
            keyframe = true,
            rotationQuarterTurns = 1,
            width = 1600,
            height = 720,
            sequence = 1,
            timestampUs = 16_666L,
            data = byteArrayOf(0, 0, 0, 1, 0x65, 0x01),
        )
        controller.sendVideoPacket(rotated)
        val opened = link.openFromCompanion(link.receivedVideoFrames.single())
        assertEquals(rotated, decodeVideoPacket(opened.payload))
    }

    @Test
    fun hostVideoFeedbackReachesCaptureWithoutDroppingControl() {
        val capture = RecordingCapture()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now).also { link = it }
        }
        val injector = RecordingInjector()
        val controller = controller(
            connector = connector,
            videoCapture = capture,
            controlInjector = injector,
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)

        val pressure = VideoFeedback(pressure = true, droppedFrames = 2, decodeErrors = 1)
        val healthy = VideoFeedback.HEALTHY
        link.sendHostFeedback(pressure)
        link.sendHostFeedback(healthy)
        link.sendHostControl(ControlEvent.VolumeUp)
        awaitUntil { capture.feedbacks.size == 2 && injector.events.size == 1 }
        assertEquals(listOf(pressure, healthy), capture.feedbacks.toList())
        assertEquals(listOf<ControlEvent>(ControlEvent.VolumeUp), injector.events.toList())
    }

    @Test
    fun captureFailureAndShutdownCancelInjectedGesture() {
        val trust = InMemoryTrustStore()
        val injector = RecordingInjector()
        val connector = FakeConnector { _, _ -> FakePairingHostLink(hostId, payload, now) }
        val controller = controller(
            trust = trust,
            connector = connector,
            controlInjector = injector,
        )
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)
        controller.captureFailed("Screen capture permission is required.")
        assertEquals(1, injector.cancels)
        controller.shutdown()
        assertTrue(injector.cancels >= 2)
    }

    @Test
    fun adbLaunchWithPairingPayloadConnectsLoopbackShowsSasAndPinsTrust() {
        val lanPayload = PairingPayload.generate("192.168.1.20", 47654, hostId.public, now)
        val trust = InMemoryTrustStore()
        lateinit var link: FakePairingHostLink
        val connector = FakeConnector { address, port ->
            assertEquals("127.0.0.1", address)
            assertEquals(47654, port)
            FakePairingHostLink(hostId, lanPayload, now).also { link = it }
        }
        val controller = controller(trust = trust, connector = connector)

        controller.onAdbLaunch(47654, lanPayload.encode())

        assertEquals(1, connector.connectCount)
        assertEquals("127.0.0.1", connector.lastAddress)
        assertEquals(47654, connector.lastPort)
        val awaiting = controller.state as CompanionState.AwaitingSas
        assertEquals(link.host.sasDigits(), awaiting.sasDigits)
        assertEquals(link.host.sas(), awaiting.sasWords)
        assertTrue("trust must stay empty until confirm", trust.list().isEmpty())

        controller.confirmSas()

        val connected = controller.state as CompanionState.Connected
        assertEquals(hostId.public, connected.host.publicKey)
        assertEquals(1, trust.list().size)
        assertEquals("192.168.1.20", trust.list().single().endpoint?.address)
    }

    @Test
    fun adbLaunchTrustedReconnectUsesLoopbackWithoutPayloadAndKeepsEndpoint() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("192.168.1.20", 47654), now))
        }
        val connector = FakeConnector { _, _ -> FakeSessionHostLink(hostId, hostTrust) }
        val controller = controller(trust = trust, identityStore = identityStore, connector = connector)

        controller.onAdbLaunch(47654, null)

        val connected = controller.state as CompanionState.Connected
        assertEquals(hostId.public, connected.host.publicKey)
        assertEquals(1, connector.connectCount)
        assertEquals("127.0.0.1", connector.lastAddress)
        assertEquals(47654, connector.lastPort)
        assertEquals(Endpoint("192.168.1.20", 47654), trust.list().single().endpoint)
    }

    @Test
    fun adbLaunchMalformedPayloadFailsWithoutFallbackToTrustedHost() {
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Recent Desktop", Endpoint("192.168.1.20", 47654), now))
        }
        val connector = FakeConnector { _, _ ->
            throw AssertionError("malformed ADB payload must not connect or reconnect")
        }
        val controller = controller(trust = trust, connector = connector)

        for (malformed in listOf("{not json", """{"version":1}""")) {
            controller.onAdbLaunch(47654, malformed)

            val failed = controller.state as CompanionState.Failed
            assertTrue(
                failed.message,
                failed.message.contains("Invalid QR pairing payload", ignoreCase = true),
            )
            assertEquals(0, connector.connectCount)
            assertEquals(1, trust.list().size)
        }
    }

    @Test
    fun adbLaunchTrustedReconnectIgnoresExpiredPairingPayload() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "USB Desktop", null, now))
        }
        val expired = PairingPayload.generate("192.168.1.20", 47654, hostId.public, now - 500)
        val connector = FakeConnector { _, _ -> FakeSessionHostLink(hostId, hostTrust) }
        val controller = controller(trust = trust, identityStore = identityStore, connector = connector)

        controller.onAdbLaunch(47654, expired.encode())

        assertTrue(controller.state is CompanionState.Connected)
        assertEquals("127.0.0.1", connector.lastAddress)
        assertEquals(1, connector.connectCount)
    }

    @Test
    fun adbPairingWithExpiredPayloadFailsWithoutConnectingOrTrust() {
        val expired = PairingPayload.generate("192.168.1.20", 47654, hostId.public, now - 500)
        val trust = InMemoryTrustStore()
        val connector = FakeConnector { _, _ ->
            throw AssertionError("expired ADB payload must not connect")
        }
        val controller = controller(trust = trust, connector = connector)

        controller.onAdbLaunch(47654, expired.encode())

        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("expired", ignoreCase = true))
        assertEquals(0, connector.connectCount)
        assertTrue(trust.list().isEmpty())
    }

    @Test
    fun adbLaunchWithoutTrustOrPayloadFailsWithoutConnectingOrTrust() {
        val trust = InMemoryTrustStore()
        val connector = FakeConnector { _, _ ->
            throw AssertionError("no trusted host to reconnect")
        }
        val controller = controller(trust = trust, connector = connector)

        controller.onAdbLaunch(47654, null)

        assertTrue(controller.state is CompanionState.Failed)
        assertEquals(0, connector.connectCount)
        assertTrue(trust.list().isEmpty())
    }


    @Test
    fun reconnectBackoffIsBoundedResetsAfterSuccessAndStopsOnEndSessionAndForget() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        var clockMs = 10_000L
        val scheduler = RecordingScheduler()
        var refuse = true
        var failVideoSend = false
        val links = mutableListOf<FakeSessionHostLink>()
        val connector = FakeConnector { _, _ ->
            if (refuse) throw IOException("connection refused")
            FakeSessionHostLink(hostId, hostTrust, failVideoSend = failVideoSend).also {
                links.add(it)
            }
        }
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
            nowMillis = { clockMs },
            reconnectScheduler = scheduler::schedule,
        )

        val expectedDelays = listOf(500L, 1_000L, 2_000L, 4_000L, 8_000L, 16_000L, 30_000L, 30_000L)
        controller.autoReconnect()
        for (i in expectedDelays.indices) {
            assertEquals(i + 1, connector.connectCount)
            assertEquals(i + 1, controller.reconnectAttempts())
            assertEquals(expectedDelays[i], controller.nextRetryDelayMs())
            val (delay, task) = scheduler.tasks.last()
            assertEquals(expectedDelays[i], delay)

            // Early network/lifecycle triggers must not bypass the bounded backoff.
            clockMs += delay - 1
            controller.autoReconnect()
            assertEquals(i + 1, connector.connectCount)

            if (i < expectedDelays.lastIndex) {
                clockMs += 1
                task()
            } else {
                val staleTask = task
                controller.endSession()
                assertNull(controller.nextRetryDelayMs())
                assertEquals(0, controller.reconnectAttempts())
                assertTrue(controller.state is CompanionState.Pairing)
                clockMs += 30_000
                staleTask()
                assertEquals(i + 1, connector.connectCount)
                assertEquals(1, trust.list().size)
            }
        }

        // A successful trusted reconnect resets the backoff for a later drop.
        refuse = false
        failVideoSend = true
        clockMs += 1
        controller.autoReconnect()
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(0, controller.reconnectAttempts())
        assertNull(controller.nextRetryDelayMs())
        val successLink = links.single()
        val finalAttempts = connector.connectCount

        controller.sendVideoPacket(sampleVideoPacket(1))
        awaitUntil { controller.state is CompanionState.Failed }
        assertTrue(successLink.closed)
        assertEquals(1, controller.reconnectAttempts())
        assertEquals(500L, controller.nextRetryDelayMs())
        val (forgetDelay, forgetTask) = scheduler.tasks.last()
        assertEquals(500L, forgetDelay)

        // Forget removes the pin and cancels both pending and future automatic reconnects.
        controller.forgetHost(hostId.public)
        assertTrue(trust.list().isEmpty())
        assertTrue(controller.state is CompanionState.Pairing)
        assertNull(controller.nextRetryDelayMs())
        assertEquals(0, controller.reconnectAttempts())
        clockMs += 1_000
        forgetTask()
        controller.autoReconnect()
        assertEquals(finalAttempts, connector.connectCount)
        assertTrue(controller.state is CompanionState.Pairing)
    }

    @Test
    fun linkLossStopsCaptureInjectionAndTrustedReconnectReKeysWithoutStaleStreams() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        val capture = RecordingCapture()
        val injector = RecordingInjector()
        var clockMs = 0L
        val scheduler = RecordingScheduler()
        val links = mutableListOf<FakeSessionHostLink>()
        lateinit var controller: CompanionController
        val connector = FakeConnector { _, _ ->
            if (links.isNotEmpty()) {
                assertTrue(controller.state is CompanionState.Connecting)
                assertEquals(1, capture.stops)
                assertTrue(injector.cancels >= 1)
            }
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
            videoCapture = capture,
            controlInjector = injector,
            nowMillis = { clockMs },
            reconnectScheduler = scheduler::schedule,
        )

        controller.reconnect(trust.list().single())
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, capture.starts)
        val first = links.single()
        first.sendHostControl(ControlEvent.VolumeUp)
        awaitUntil { injector.events.size == 1 }
        val oldSealedFrame = first.sealHostControl(ControlEvent.VolumeDown)
        val cancelsBeforeLoss = injector.cancels

        first.disconnect()
        awaitUntil { controller.state is CompanionState.Failed }
        val lost = controller.state as CompanionState.Failed
        assertTrue(lost.message.contains("Mirror Session lost"))
        assertTrue(first.closed)
        assertEquals(1, capture.stops)
        assertTrue(injector.cancels > cancelsBeforeLoss)
        assertEquals(1, injector.events.size)
        assertEquals(500L, controller.nextRetryDelayMs())

        // No video or control leaves while reconnecting/waiting for retry.
        controller.sendVideoPacket(sampleVideoPacket(2))
        assertTrue(first.receivedVideoFrames.isEmpty())
        assertEquals(1, injector.events.size)

        clockMs += 500
        val (delay, retryTask) = scheduler.tasks.single()
        assertEquals(500L, delay)
        retryTask()
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(2, links.size)
        val second = links[1]
        assertTrue(first.closed)
        assertEquals(2, capture.starts)
        assertEquals(0, controller.reconnectAttempts())
        assertNull(controller.nextRetryDelayMs())

        // The new Link has fresh keys and receives only new video, never the old Link's frames.
        controller.sendVideoPacket(sampleVideoPacket(3))
        assertEquals(1, second.receivedVideoFrames.size)
        assertTrue(first.receivedVideoFrames.isEmpty())

        // A frame sealed with the old session keys is rejected on the new Link and never injected.
        second.injectRawFrame(oldSealedFrame)
        awaitUntil { controller.state is CompanionState.Failed }
        Thread.sleep(80)
        assertEquals(1, injector.events.size)
        assertFalse(controller.state is CompanionState.Connected)
    }

    @Test
    fun nonControlSessionFramesAreOpenedAndRejectedIncludingTamperedOnes() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        val links = mutableListOf<FakeSessionHostLink>()
        val connector = FakeConnector { _, _ ->
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
        )

        controller.reconnect(trust.list().single())
        assertTrue(controller.state is CompanionState.Connected)
        val tamperedLink = links.single()
        val sealedHeartbeat = tamperedLink.sealHostFrame(FrameKind.HEARTBEAT, byteArrayOf(1))
        tamperedLink.injectRawFrame(
            Frame(
                sealedHeartbeat.kind,
                sealedHeartbeat.payload.copyOf().also { it[10] = (it[10].toInt() xor 0x80).toByte() },
            ),
        )
        awaitUntil { controller.state is CompanionState.Failed }
        Thread.sleep(60)
        assertTrue((controller.state as CompanionState.Failed).message.contains("Mirror Session lost"))
        assertTrue(tamperedLink.closed)

        controller.reconnect(trust.list().single())
        assertTrue(controller.state is CompanionState.Connected)
        val unexpectedLink = links[1]
        unexpectedLink.injectRawFrame(unexpectedLink.sealHostFrame(FrameKind.HEARTBEAT, byteArrayOf(2)))
        awaitUntil { controller.state is CompanionState.Failed }
        Thread.sleep(60)
        val failed = controller.state as CompanionState.Failed
        assertTrue(failed.message.contains("unexpected session frame"))
        assertTrue(unexpectedLink.closed)
    }

    @Test
    fun forgetTrustRemovesPersistedPinnedKeyAndEndpointAndPreventsAutoReconnect() {
        val dir = java.nio.file.Files.createTempDirectory("openmirror-trust").toFile()
        val file = java.io.File(dir, "trust.json")
        try {
            val store = FileTrustStore(file)
            store.add(
                TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now),
            )
            assertTrue(file.readText().contains("127.0.0.1"))
            var clockMs = 0L
            val scheduler = RecordingScheduler()
            val connector = FakeConnector { _, _ -> throw IOException("connection refused") }
            val controller = controller(
                trust = store,
                connector = connector,
                nowMillis = { clockMs },
                reconnectScheduler = scheduler::schedule,
            )

            controller.autoReconnect()
            assertEquals(1, connector.connectCount)
            assertEquals(500L, controller.nextRetryDelayMs())
            val scheduledTask = scheduler.tasks.single().second

            controller.forgetHost(hostId.public)
            assertTrue(controller.trustedHosts().isEmpty())
            assertNull(controller.nextRetryDelayMs())
            assertEquals(0, controller.reconnectAttempts())
            val reopened = FileTrustStore(file)
            assertTrue(reopened.list().isEmpty())
            assertFalse(file.readText().contains("127.0.0.1"))

            clockMs += 1_000
            scheduledTask()
            controller.autoReconnect()
            assertEquals(1, connector.connectCount)
            assertTrue(controller.state is CompanionState.Pairing)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun linkPolicyPrefersLanAndFallsBackToUsbForTheSameTrustedDevice() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("192.168.1.5", 5000), now))
        }
        val capture = RecordingCapture()
        val injector = RecordingInjector()
        var clockMs = 0L
        val scheduler = RecordingScheduler()
        val lanLinks = mutableListOf<FakeSessionHostLink>()
        val connector = FakeConnector { _, _ ->
            FakeSessionHostLink(hostId, hostTrust).also { lanLinks.add(it) }
        }
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
            videoCapture = capture,
            controlInjector = injector,
            nowMillis = { clockMs },
            reconnectScheduler = scheduler::schedule,
        )

        // LAN-paired trusted host reconnects over USB as fallback without losing its endpoint.
        val usb = FakeSessionHostLink(hostId, hostTrust)
        controller.onUsbAttached(usb)
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(0, connector.connectCount)
        assertEquals(1, trust.list().size)
        assertEquals(Endpoint("192.168.1.5", 5000), trust.list().single().endpoint)
        assertEquals(1, capture.starts)
        usb.sendHostControl(ControlEvent.VolumeUp)
        awaitUntil { injector.events.size == 1 }
        val cancelsBeforeSwitch = injector.cancels

        // LAN discovery is preferred: old USB Link is torn down before a fresh LAN handshake.
        controller.onDiscoveredEndpoint(Endpoint("192.168.1.9", 6000))
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, connector.connectCount)
        assertTrue(usb.closed)
        assertEquals(1, capture.stops)
        assertEquals(2, capture.starts)
        assertTrue(injector.cancels > cancelsBeforeSwitch)
        assertEquals(Endpoint("192.168.1.9", 6000), trust.list().single().endpoint)
        val lan = lanLinks.single()

        // While LAN is active USB candidates are rejected and never mix streams.
        val extraUsb = FakeSessionHostLink(hostId, hostTrust)
        controller.onUsbAttached(extraUsb)
        assertTrue(extraUsb.closed)
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, connector.connectCount)
        controller.sendVideoPacket(sampleVideoPacket(1))
        assertEquals(1, lan.receivedVideoFrames.size)
        assertTrue(usb.receivedVideoFrames.isEmpty())
        controller.onUsbDetached()
        assertTrue(controller.state is CompanionState.Connected)

        // USB detach falls back to the stored LAN endpoint with backoff.
        controller.endSession()
        assertTrue(controller.state is CompanionState.Pairing)
        val usbAgain = FakeSessionHostLink(hostId, hostTrust)
        controller.onUsbAttached(usbAgain)
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, connector.connectCount)
        controller.onUsbDetached()
        assertTrue(controller.state is CompanionState.Pairing)
        assertEquals(500L, controller.nextRetryDelayMs())
        assertEquals(1, scheduler.tasks.size)
        clockMs += 500
        scheduler.tasks.single().second()
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(2, connector.connectCount)
        assertEquals(Endpoint("192.168.1.9", 6000), trust.list().single().endpoint)
    }

    @Test
    fun failedAndExpiredPairingOffersRetryWithoutTrustRemnants() {
        val trust = InMemoryTrustStore()
        var tamper = true
        val connector = FakeConnector { _, _ ->
            FakePairingHostLink(hostId, payload, now, tamperResponse = tamper)
        }
        val controller = controller(trust = trust, connector = connector)
        controller.pairFromQr(payload.encode())
        assertTrue(controller.state is CompanionState.Failed)
        assertTrue(trust.list().isEmpty())
        controller.retry()
        assertTrue(controller.state is CompanionState.Pairing)
        assertTrue(trust.list().isEmpty())

        tamper = false
        controller.pairFromQr(payload.encode())
        assertTrue(controller.state is CompanionState.AwaitingSas)
        assertTrue(trust.list().isEmpty())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, trust.list().size)
        assertEquals(hostId.public, trust.list().single().publicKey)

        val expiredNow = payload.expiresAt
        val expiredTrust = InMemoryTrustStore()
        var linkToReturn: Link? = null
        val expiredConnector = FakeConnector { _, _ ->
            linkToReturn ?: throw AssertionError("expired offer must not connect")
        }
        val expiredController = controller(
            trust = expiredTrust,
            connector = expiredConnector,
            clock = { expiredNow },
        )
        expiredController.pairFromQr(payload.encode())
        val failed = expiredController.state as CompanionState.Failed
        assertTrue(failed.message.contains("expired", ignoreCase = true))
        assertTrue(expiredTrust.list().isEmpty())
        assertEquals(0, expiredConnector.connectCount)
        expiredController.retry()
        assertTrue(expiredController.state is CompanionState.Pairing)

        val freshPayload = PairingPayload.generate("127.0.0.1", 47654, hostId.public, expiredNow)
        linkToReturn = FakePairingHostLink(hostId, freshPayload, expiredNow)
        expiredController.pairFromQr(freshPayload.encode())
        assertTrue(expiredController.state is CompanionState.AwaitingSas)
        assertTrue(expiredTrust.list().isEmpty())
        expiredController.confirmSas()
        assertTrue(expiredController.state is CompanionState.Connected)
        assertEquals(1, expiredTrust.list().size)
        assertEquals(hostId.public, expiredTrust.list().single().publicKey)
    }

    @Test
    fun reconnectBackoffJitterIsCappedAndReset() {
        val backoff = ReconnectBackoff(100L, 500L) { 20 }
        assertEquals(120L, backoff.nextDelayMs())
        assertEquals(240L, backoff.nextDelayMs())
        assertEquals(480L, backoff.nextDelayMs())
        assertEquals(500L, backoff.nextDelayMs())
        assertEquals(4, backoff.attempts)
        backoff.reset()
        assertEquals(0, backoff.attempts)
        assertEquals(120L, backoff.nextDelayMs())
    }

    @Test
    fun manualReconnectFromFailedScreenUsesSamePinnedHost() {
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("127.0.0.1", 5000), now))
        }
        var refuse = true
        // Use a real host trust containing the Companion identity for the successful retry.
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val links = mutableListOf<FakeSessionHostLink>()
        val retryConnector = FakeConnector { _, _ ->
            if (refuse) throw IOException("connection refused")
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = retryConnector,
        )

        controller.reconnect(trust.list().single())
        assertTrue(controller.state is CompanionState.Failed)
        assertEquals(1, retryConnector.connectCount)
        assertEquals(1, trust.list().size)

        refuse = false
        controller.reconnect(controller.trustedHosts().single())
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(2, retryConnector.connectCount)
        assertEquals(1, links.size)
    }

    @Test
    fun adbLaunchMarksLinkUsbAndLanDiscoveryPreemptsItOnlyForMatchingIdentity() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "Office Desktop", Endpoint("192.168.1.5", 5000), now))
        }
        val otherHost = KeyPair.generate()
        val links = mutableListOf<FakeSessionHostLink>()
        val connector = FakeConnector { _, _ ->
            FakeSessionHostLink(hostId, hostTrust).also { links.add(it) }
        }
        val capture = RecordingCapture()
        lateinit var controller: CompanionController
        controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
            videoCapture = capture,
        )

        controller.onAdbLaunch(47654, null)
        assertTrue(controller.state is CompanionState.Connected)
        assertEquals(1, connector.connectCount)
        val adbLink = links.single()
        assertEquals(1, capture.starts)

        // A different advertised Host identity must not tear down the active ADB Link.
        controller.onDiscoveredEndpoint(Endpoint("192.168.1.9", 6000), otherHost.public)
        assertTrue(controller.state is CompanionState.Connected)
        assertFalse(adbLink.closed)
        assertEquals(1, connector.connectCount)

        // The matching Host identity switches ADB -> LAN through a fresh handshake.
        controller.onDiscoveredEndpoint(Endpoint("192.168.1.9", 6000), hostId.public)
        assertTrue(controller.state is CompanionState.Connected)
        assertTrue(adbLink.closed)
        assertEquals(2, connector.connectCount)
        assertEquals("192.168.1.9", connector.lastAddress)
        assertEquals(6000, connector.lastPort)
        assertEquals(2, capture.starts)
        assertEquals(Endpoint("192.168.1.9", 6000), trust.list().single().endpoint)
    }

    @Test
    fun discoveryMatchesPinnedIdentityAndSkipsAmbiguousLegacyAds() {
        val identityStore = MemoryIdentityStore()
        val companionId = IdentityManager(identityStore).loadOrCreate()
        val hostTrust = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, "Phone", null, now))
        }
        val secondHost = KeyPair.generate()
        val trust = InMemoryTrustStore().apply {
            add(TrustedPeer(hostId.public, "First Desktop", Endpoint("192.168.1.5", 5000), now))
            add(TrustedPeer(secondHost.public, "Second Desktop", Endpoint("192.168.1.6", 5000), now + 10))
        }
        val links = mutableListOf<Pair<String, FakeSessionHostLink>>()
        val connector = FakeConnector { address, _ ->
            val key = if (address == "192.168.1.6") secondHost else hostId
            FakeSessionHostLink(key, hostTrust).also { links.add(address to it) }
        }
        val controller = controller(
            trust = trust,
            identityStore = identityStore,
            connector = connector,
        )

        // A generic TXT-less advertisement is ambiguous with two trusted Hosts.
        controller.onDiscoveredEndpoint(Endpoint("192.168.1.9", 6000), null)
        assertTrue(controller.state is CompanionState.Pairing)
        assertEquals(0, connector.connectCount)

        // An untrusted identity is ignored.
        controller.onDiscoveredEndpoint(Endpoint("192.168.1.9", 6000), KeyPair.generate().public)
        assertEquals(0, connector.connectCount)

        // The advertised identity chooses its pinned Host, not the most-recently paired one.
        controller.onDiscoveredEndpoint(Endpoint("192.168.1.6", 6000), secondHost.public)
        val connected = controller.state as CompanionState.Connected
        assertEquals(secondHost.public, connected.host.publicKey)
        assertEquals(1, connector.connectCount)
        assertEquals("192.168.1.6", links.single().first)
        assertEquals(
            Endpoint("192.168.1.6", 6000),
            trust.get(secondHost.public)?.endpoint,
        )
        assertEquals(
            Endpoint("192.168.1.5", 5000),
            trust.get(hostId.public)?.endpoint,
        )
    }

    private fun notificationCandidate(
        key: String,
        packageName: String = "com.example.chat",
        text: String = "Dinner at 7?",
        ongoing: Boolean = false,
        foregroundService: Boolean = false,
        groupSummary: Boolean = false,
    ) = NotificationCandidate(
        packageName = packageName,
        key = key,
        appLabel = "Messages",
        title = "Alex",
        text = text,
        ongoing = ongoing,
        foregroundService = foregroundService,
        groupSummary = groupSummary,
    )

    @Test
    fun forwardsMirrorNotificationOnlyWhileTrustedSessionIsConnected() {
        lateinit var link: FakePairingHostLink
        val controller = controller(
            connector = FakeConnector { _, _ ->
                FakePairingHostLink(hostId, payload, now).also { link = it }
            },
        )

        assertFalse(controller.onNotificationPosted(notificationCandidate("before-trust")))
        controller.pairFromQr(payload.encode())
        assertFalse(controller.onNotificationPosted(notificationCandidate("awaiting-sas")))

        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)
        assertTrue(controller.onNotificationPosted(notificationCandidate("connected")))
        assertEquals(
            listOf(NotificationPayload(1, "Messages", "Alex", "Dinner at 7?")),
            link.receivedNotifications,
        )

        controller.endSession()
        assertFalse(controller.onNotificationPosted(notificationCandidate("after-end")))
        assertEquals(1, link.receivedNotifications.size)
    }

    @Test
    fun connectedControllerSkipsOwnOngoingSummaryUpdatesAndNoBackfill() {
        lateinit var link: FakePairingHostLink
        val controller = controller(
            connector = FakeConnector { _, _ ->
                FakePairingHostLink(hostId, payload, now).also { link = it }
            },
        )
        assertFalse(controller.onNotificationPosted(notificationCandidate("pre-connect")))
        controller.pairFromQr(payload.encode())
        controller.confirmSas()
        assertTrue(controller.state is CompanionState.Connected)

        assertFalse(controller.onNotificationPosted(notificationCandidate("pre-connect", text = "Updated")))
        assertFalse(
            controller.onNotificationPosted(
                notificationCandidate("own", packageName = "com.openmirror.app"),
            ),
        )
        assertFalse(controller.onNotificationPosted(notificationCandidate("ongoing", ongoing = true)))
        assertFalse(
            controller.onNotificationPosted(notificationCandidate("fg", foregroundService = true)),
        )
        assertFalse(controller.onNotificationPosted(notificationCandidate("summary", groupSummary = true)))
        assertTrue(controller.onNotificationPosted(notificationCandidate("fresh")))
        assertFalse(controller.onNotificationPosted(notificationCandidate("fresh", text = "Edit")))

        controller.onNotificationRemoved("fresh")
        assertTrue(controller.onNotificationPosted(notificationCandidate("fresh", text = "Again")))
        assertEquals(
            listOf("Dinner at 7?", "Again"),
            link.receivedNotifications.map { it.text },
        )
    }

    @Test
    fun adbLaunchConnectingStateIdentifiesUsbBeforeConnecting() {
        val lanPayload = PairingPayload.generate("192.168.1.20", 47654, hostId.public, now)
        lateinit var controller: CompanionController
        var observed: CompanionState? = null
        val connector = FakeConnector { _, _ ->
            observed = controller.state
            FakePairingHostLink(hostId, lanPayload, now)
        }
        controller = controller(connector = connector)
        controller.onAdbLaunch(47654, lanPayload.encode())
        val connecting = observed as CompanionState.Connecting
        assertTrue(connecting.viaUsb)
        assertEquals("192.168.1.20", connecting.hostName)
        assertTrue(controller.state is CompanionState.AwaitingSas)
    }

}
