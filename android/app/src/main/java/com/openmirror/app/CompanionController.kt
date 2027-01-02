package com.openmirror.app

import com.openmirror.protocol.ControlEvent
import com.openmirror.protocol.EncryptedSession
import com.openmirror.protocol.Endpoint
import com.openmirror.protocol.Frame
import com.openmirror.protocol.FrameKind
import com.openmirror.protocol.PairingCompanion
import com.openmirror.protocol.PairingMessage
import com.openmirror.protocol.PairingPayload
import com.openmirror.protocol.ProtocolException
import com.openmirror.protocol.PublicKey
import com.openmirror.protocol.Role
import com.openmirror.protocol.SessionHandshakeMessage
import com.openmirror.protocol.SessionInitiator
import com.openmirror.protocol.TrustStore
import com.openmirror.protocol.TrustedPeer
import com.openmirror.protocol.VideoFeedback
import com.openmirror.protocol.VideoPacket
import com.openmirror.protocol.decodeControl
import com.openmirror.protocol.decodePairingMessage
import com.openmirror.protocol.decodeSessionHandshake
import com.openmirror.protocol.decodeVideoCapability
import com.openmirror.protocol.decodeTrustRevoke
import com.openmirror.protocol.decodeVideoFeedback
import com.openmirror.protocol.encodeNotification
import com.openmirror.protocol.encodePairingMessage
import com.openmirror.protocol.encodeSessionHandshake
import com.openmirror.protocol.encodeTrustRevoke
import com.openmirror.protocol.encodeVideoPacket

private const val USB_HOST_NAME = "Desktop"

private object DefaultReconnectScheduler {
    private val executor = java.util.concurrent.Executors.newSingleThreadScheduledExecutor { runnable ->
        Thread(runnable, "openmirror-reconnect").apply { isDaemon = true }
    }

    fun schedule(delayMs: Long, task: () -> Unit) {
        executor.schedule(
            { task() },
            delayMs.coerceAtLeast(0L),
            java.util.concurrent.TimeUnit.MILLISECONDS,
        )
    }
}

sealed class CompanionState {
    data object Pairing : CompanionState()
    data class AwaitingSas(
        val hostName: String,
        val sasDigits: String,
        val sasWords: String,
    ) : CompanionState()
    data class Connecting(
        val hostName: String,
        val reconnecting: Boolean = false,
        val viaUsb: Boolean = false,
    ) : CompanionState()
    data class Connected(val host: TrustedPeer) : CompanionState()
    data class Failed(val message: String) : CompanionState()
}

private class PendingPairing(
    val companion: PairingCompanion,
    val payload: PairingPayload?,
    val hostName: String,
    val pairedAt: Long,
)

/** Starts and stops screen capture; MainActivity wraps MediaProjection consent and the service. */
interface VideoCaptureControl {
    fun start()
    fun stop()
    fun onFeedback(feedback: VideoFeedback) = Unit
}

object NoVideoCapture : VideoCaptureControl {
    override fun start() = Unit
    override fun stop() = Unit
}

/** Injects authenticated control events into Android Accessibility (JVM tests use a fake). */
interface ControlInjector {
    fun inject(event: ControlEvent)
    fun cancel()
}

object NoControlInjector : ControlInjector {
    override fun inject(event: ControlEvent) = Unit
    override fun cancel() = Unit
}

// JVM-testable Companion session controller over injected Link and Trust seams.
class CompanionController(
    private val identityManager: IdentityManager,
    private val trustStore: TrustStore,
    private val connector: LinkConnector,
    private val nowUnix: () -> Long = { System.currentTimeMillis() / 1000 },
    private val receiveTimeoutMs: Long = 30_000,
    private val connectTimeoutMs: Long = 8_000,
    private val listener: (CompanionState) -> Unit = {},
    private val deviceName: String? = null,
    private val videoCapture: VideoCaptureControl = NoVideoCapture,
    private val controlInjector: ControlInjector = NoControlInjector,
    private val controlReceiveTimeoutMs: Long = 1_000,
    private val nowMillis: () -> Long = { System.currentTimeMillis() },
    reconnectInitialMs: Long = 500L,
    reconnectMaxMs: Long = 30_000L,
    reconnectJitterPercent: () -> Int = {
        kotlin.random.Random.nextInt(ReconnectBackoff.JITTER_MAX_PERCENT + 1)
    },
    private val reconnectScheduler: (Long, () -> Unit) -> Unit = DefaultReconnectScheduler::schedule,
    private val onSessionEnded: () -> Unit = {},
) {
    @Volatile
    var state: CompanionState = CompanionState.Pairing
        private set

    private val sessionLock = Any()
    @Volatile
    private var link: Link? = null
    @Volatile
    private var linkIsUsb: Boolean = false
    private var pending: PendingPairing? = null
    @Volatile
    private var encrypted: EncryptedSession? = null
    @Volatile
    private var videoReady: Boolean = false
    @Volatile
    private var captureActive: Boolean = false
    private val notificationPlanner = NotificationForwardPlanner()
    private val reconnectBackoff = ReconnectBackoff(
        reconnectInitialMs,
        reconnectMaxMs,
        reconnectJitterPercent,
    )
    private var nextReconnectAtMs: Long? = null
    private var reconnectGeneration: Long = 0L
    @Volatile
    private var reconnectHostKey: PublicKey? = null

    fun trustedHosts(): List<TrustedPeer> = trustStore.list()

    fun reconnectAttempts(): Int = reconnectBackoff.attempts

    fun reconnectTarget(): TrustedPeer? =
        reconnectHostKey?.let { key -> trustStore.get(key) }

    fun nextRetryDelayMs(): Long? {
        val next = nextReconnectAtMs ?: return null
        return (next - nowMillis()).coerceAtLeast(0L)
    }

    fun pairFromQr(payloadJson: String) {
        pairFromPayload(payloadJson, connectAddress = null, connectPort = null)
    }

    private fun pairFromPayload(
        payloadJson: String,
        connectAddress: String?,
        connectPort: Int?,
        viaUsb: Boolean = false,
    ) {
        if (state is CompanionState.Connected ||
            state is CompanionState.AwaitingSas ||
            state is CompanionState.Connecting
        ) {
            return
        }
        cancelScheduledReconnect(resetBackoff = true)
        val payload = parsePairingPayload(payloadJson) ?: return
        val now = nowUnix()
        try {
            payload.validate(now)
        } catch (e: Exception) {
            fail(pairingError(e))
            return
        }
        val companion = try {
            PairingCompanion(identityManager.loadOrCreate(), payload, now, deviceName = deviceName)
        } catch (e: Exception) {
            fail(pairingError(e))
            return
        }
        setState(CompanionState.Connecting(payload.address, viaUsb = viaUsb))
        try {
            val connection = connector.connect(
                connectAddress ?: payload.address,
                connectPort ?: payload.port,
                connectTimeoutMs,
            )
            beginPairing(connection, companion, payload, payload.address, now, usb = viaUsb)
        } catch (e: Exception) {
            fail(pairingError(e))
        }
    }

    /** Host launched us over ADB: pair with its one-time payload or reconnect a trusted Host. */
    fun onAdbLaunch(port: Int, pairingPayload: String?) {
        if (state is CompanionState.Connected ||
            state is CompanionState.AwaitingSas ||
            state is CompanionState.Connecting
        ) {
            return
        }
        cancelScheduledReconnect(resetBackoff = true)
        if (state is CompanionState.Failed) {
            resetConnection()
            setState(CompanionState.Pairing)
        }
        val payload = pairingPayload?.let {
            parsePairingPayload(it) ?: return
        }
        val trusted = if (payload != null) {
            trustedHosts().firstOrNull { it.publicKey == payload.hostPublicKey }
        } else {
            trustedHosts().maxByOrNull { it.pairedAt }
        }
        if (trusted != null) {
            reconnectInternal(
                trusted,
                Endpoint(AdbLaunch.LOOPBACK, port),
                manual = false,
                usb = true,
                persistEndpoint = false,
            )
            return
        }
        if (pairingPayload == null) {
            fail("Could not reconnect: no trusted desktop for USB (ADB).")
            return
        }
        pairFromPayload(pairingPayload, AdbLaunch.LOOPBACK, port, viaUsb = true)
    }

    /** Pair over an already-open AOA USB bulk link; both users confirm the SAS. */
    fun pairFromUsb(connection: Link) {
        if (state is CompanionState.Connected ||
            state is CompanionState.AwaitingSas ||
            state is CompanionState.Connecting
        ) {
            runCatching { connection.close() }
            return
        }
        cancelScheduledReconnect(resetBackoff = true)
        val now = nowUnix()
        setState(CompanionState.Connecting(USB_HOST_NAME, viaUsb = true))
        try {
            val companion = PairingCompanion.forUsb(
                identityManager.loadOrCreate(),
                now,
                deviceName = deviceName,
            )
            beginPairing(connection, companion, null, USB_HOST_NAME, now, usb = true)
        } catch (e: Exception) {
            fail(pairingError(e))
        }
    }

    /** Called when an AOA accessory is attached: reconnect a trusted USB host or start USB pairing. */
    fun onUsbAttached(connection: Link) {
        if (state is CompanionState.Connected ||
            state is CompanionState.AwaitingSas ||
            state is CompanionState.Connecting
        ) {
            runCatching { connection.close() }
            return
        }
        cancelScheduledReconnect(resetBackoff = true)
        if (state is CompanionState.Failed) {
            resetConnection()
            setState(CompanionState.Pairing)
        }
        val host = trustedHosts().maxByOrNull { it.pairedAt }
        if (host != null) {
            reconnectInternal(
                host,
                null,
                manual = false,
                readyLink = connection,
                usb = true,
                persistEndpoint = false,
            )
        } else {
            pairFromUsb(connection)
        }
    }

    fun onUsbDetached() {
        if (!linkIsUsb) return
        when (val current = state) {
            is CompanionState.Connected -> {
                val host = current.host
                resetConnection()
                if (host.endpoint != null) {
                    setState(CompanionState.Pairing)
                    scheduleReconnect(host)
                } else {
                    cancelScheduledReconnect(resetBackoff = true)
                    setState(CompanionState.Pairing)
                }
            }
            is CompanionState.AwaitingSas,
            is CompanionState.Connecting -> fail("USB cable disconnected.")
            else -> Unit
        }
    }

    private fun beginPairing(
        connection: Link,
        companion: PairingCompanion,
        payload: PairingPayload?,
        hostName: String,
        pairedAt: Long,
        usb: Boolean,
    ) {
        link = connection
        linkIsUsb = usb
        connection.send(Frame(FrameKind.PAIRING, encodePairingMessage(companion.hello())))
        val responseFrame = receiveFrame(connection, FrameKind.PAIRING, "desktop response")
        val response = decodePairingMessage(responseFrame.payload) as? PairingMessage.Response
            ?: throw ProtocolException("unexpected pairing response")
        companion.handleResponse(response)
        pending = PendingPairing(companion, payload, hostName, pairedAt)
        setState(
            CompanionState.AwaitingSas(
                hostName = hostName,
                sasDigits = companion.sasDigits(),
                sasWords = companion.sas(),
            ),
        )
    }

    fun confirmSas() {
        val pendingPairing = pending ?: return
        val connection = link ?: run {
            fail("Pairing failed: Link is closed")
            return
        }
        try {
            pendingPairing.payload?.validate(nowUnix())
            connection.send(
                Frame(FrameKind.PAIRING, encodePairingMessage(pendingPairing.companion.confirmSas())),
            )
            val confirmFrame = receiveFrame(connection, FrameKind.PAIRING, "desktop confirmation")
            val confirm = decodePairingMessage(confirmFrame.payload) as? PairingMessage.Confirm
                ?: throw ProtocolException("unexpected pairing confirmation")
            pendingPairing.companion.handleConfirm(confirm)
            if (!pendingPairing.companion.isComplete()) {
                throw ProtocolException("pairing did not complete")
            }
            val trusted = pendingPairing.companion.trustedPeer()
                ?: throw ProtocolException("pairing did not complete")
            val peer = TrustedPeer(
                publicKey = trusted.publicKey,
                name = pendingPairing.payload?.address ?: pendingPairing.hostName,
                endpoint = trusted.endpoint,
                pairedAt = pendingPairing.pairedAt,
            )
            val session = EncryptedSession(pendingPairing.companion.sessionKeys(), Role.COMPANION)
            encrypted = session
            receiveVideoCapability(connection, session)
            trustStore.add(peer)
            pending = null
            cancelScheduledReconnect(resetBackoff = true)
            videoReady = true
            setState(CompanionState.Connected(peer))
            startCapture()
            startControlLoop(connection, session)
        } catch (e: Exception) {
            fail(pairingError(e))
        }
    }

    fun rejectSas() {
        fail("Pairing rejected. Nothing was saved.")
    }

    fun retry() {
        if (state is CompanionState.Failed) {
            cancelScheduledReconnect(resetBackoff = true)
            resetConnection()
            setState(CompanionState.Pairing)
        }
    }

    fun reconnect(host: TrustedPeer) {
        if (state !is CompanionState.Pairing && state !is CompanionState.Failed) return
        cancelScheduledReconnect(resetBackoff = true)
        reconnectInternal(host, host.endpoint, manual = true)
    }

    fun autoReconnect() {
        val host = synchronized(sessionLock) {
            val current = state
            val recoverable = current is CompanionState.Failed && reconnectHostKey != null
            if (current !is CompanionState.Pairing && !recoverable) return
            val next = nextReconnectAtMs
            if (next != null && nowMillis() < next) return
            nextReconnectAtMs = null
            if (recoverable) {
                trustedHosts().firstOrNull {
                    it.publicKey == reconnectHostKey && it.endpoint != null
                } ?: return
            } else {
                trustedHosts().filter { it.endpoint != null }.maxByOrNull { it.pairedAt } ?: return
            }
        }
        reconnectInternal(host, host.endpoint, manual = false)
    }

    fun onDiscoveredEndpoint(endpoint: Endpoint, hostIdentity: PublicKey? = null) {
        val current = state
        val usbSessionKey = when {
            current is CompanionState.Connected && linkIsUsb -> current.host.publicKey
            current is CompanionState.Connecting && (linkIsUsb || current.viaUsb) ->
                reconnectHostKey
            else -> null
        }
        if (usbSessionKey != null) {
            // Only the Host we are already linked to may preempt USB; a generic TXT-less ad is
            // ambiguous when another trusted Host exists.
            if (hostIdentity != null && hostIdentity != usbSessionKey) return
            if (hostIdentity == null && trustedHosts().size != 1) return
            val lanHost = trustStore.get(usbSessionKey) ?: return
            // LAN is preferred over USB; tear down the USB session before the fresh LAN handshake.
            resetConnection()
            cancelScheduledReconnect(resetBackoff = true)
            setState(CompanionState.Pairing)
            reconnectInternal(lanHost, endpoint, manual = false)
            return
        }
        if (current !is CompanionState.Pairing && current !is CompanionState.Failed) return
        val next = nextReconnectAtMs
        if (next != null && nowMillis() < next) return
        val host = when {
            hostIdentity != null -> trustStore.get(hostIdentity) ?: return
            // Legacy TXT-less advertisements are only safe with exactly one LAN-paired Host.
            trustedHosts().size == 1 -> trustedHosts().single().takeIf { it.endpoint != null }
                ?: return
            else -> return
        }
        if (current is CompanionState.Failed) {
            val expected = reconnectHostKey ?: return
            if (host.publicKey != expected) return
        }
        reconnectInternal(host, endpoint, manual = false)
    }

    fun endSession() {
        resetConnection()
        cancelScheduledReconnect(resetBackoff = true)
        setState(CompanionState.Pairing)
    }

    fun forgetHost(publicKey: PublicKey): Result<Unit> = runCatching {
        val connectedToHost = (state as? CompanionState.Connected)?.host?.publicKey == publicKey
        trustStore.remove(publicKey)
        if (connectedToHost) sendTrustRevoke()
        finishHostRemoval(publicKey)
    }

    private fun removeHostTrust(publicKey: PublicKey) {
        trustStore.remove(publicKey)
        finishHostRemoval(publicKey)
    }

    private fun finishHostRemoval(publicKey: PublicKey) {
        val connectedToHost = (state as? CompanionState.Connected)?.host?.publicKey == publicKey
        val pairingHost =
            (pending?.payload?.hostPublicKey ?: pending?.companion?.hostIdentityValue()) == publicKey
        val reconnectingToHost = reconnectHostKey == publicKey
        if (connectedToHost || pairingHost || reconnectingToHost) {
            cancelScheduledReconnect(resetBackoff = true)
            resetConnection()
            setState(CompanionState.Pairing)
        } else {
            listener(state)
        }
    }

    private fun sendTrustRevoke() {
        val connection = link ?: return
        val session = encrypted ?: return
        runCatching {
            connection.send(session.seal(Frame(FrameKind.TRUST_REVOKE, encodeTrustRevoke())))
        }
    }

    fun shutdown() {
        resetConnection()
        cancelScheduledReconnect(resetBackoff = true)
    }

    private fun reconnectInternal(
        host: TrustedPeer,
        endpoint: Endpoint?,
        manual: Boolean,
        readyLink: Link? = null,
        usb: Boolean = false,
        persistEndpoint: Boolean = true,
    ) {
        if (endpoint == null && readyLink == null) {
            if (manual) fail("Could not reconnect: connect this desktop with a USB cable")
            return
        }
        val recoverable = state is CompanionState.Failed && reconnectHostKey == host.publicKey
        synchronized(sessionLock) { reconnectHostKey = host.publicKey }
        prepareForReconnect(readyLink, usb)
        setState(CompanionState.Connecting(host.name, reconnecting = true, viaUsb = usb))
        var connection: Link? = readyLink
        try {
            val initiator = SessionInitiator(
                identityManager.loadOrCreate(),
                Role.COMPANION,
                host.publicKey,
                deviceName = deviceName,
            )
            val activeLink = connection ?: run {
                val target = requireNotNull(endpoint)
                connector.connect(target.address, target.port, connectTimeoutMs).also {
                    connection = it
                }
            }
            link = activeLink
            linkIsUsb = usb
            activeLink.send(Frame(FrameKind.HANDSHAKE, encodeSessionHandshake(initiator.hello())))
            val responseFrame = receiveFrame(activeLink, FrameKind.HANDSHAKE, "desktop response")
            val response = decodeSessionHandshake(responseFrame.payload) as? SessionHandshakeMessage.Response
                ?: throw ProtocolException("unexpected session response")
            initiator.handleResponse(response)
            activeLink.send(Frame(FrameKind.HANDSHAKE, encodeSessionHandshake(initiator.confirm())))
            val confirmFrame = receiveFrame(activeLink, FrameKind.HANDSHAKE, "desktop confirmation")
            val confirm = decodeSessionHandshake(confirmFrame.payload) as? SessionHandshakeMessage.Confirm
                ?: throw ProtocolException("unexpected session confirmation")
            initiator.handleConfirm(confirm)
            if (!initiator.isComplete()) {
                throw ProtocolException("session handshake did not complete")
            }
            val updated = if (persistEndpoint && host.endpoint != endpoint) {
                host.copy(endpoint = endpoint)
            } else {
                host
            }
            val session = EncryptedSession(initiator.sessionKeys(), Role.COMPANION)
            encrypted = session
            receiveVideoCapability(activeLink, session)
            if (updated != host) trustStore.add(updated)
            cancelScheduledReconnect(resetBackoff = true)
            videoReady = true
            setState(CompanionState.Connected(updated))
            startCapture()
            startControlLoop(activeLink, session)
        } catch (e: Exception) {
            if (manual) {
                fail("Could not reconnect: ${reason(e)}")
            } else {
                resetConnection()
                if (recoverable) {
                    setState(CompanionState.Failed("Could not reconnect: ${reason(e)}"))
                } else {
                    setState(CompanionState.Pairing)
                }
                scheduleReconnect(host)
            }
        }
    }

    private fun prepareForReconnect(readyLink: Link?, usb: Boolean) {
        videoReady = false
        val old = synchronized(sessionLock) {
            pending = null
            encrypted = null
            linkIsUsb = usb
            val current = link
            link = readyLink
            controlInjector.cancel()
            current
        }
        stopCaptureIfActive()
        if (old != null && old !== readyLink) {
            runCatching { old.close() }
        }
    }

    private fun cancelScheduledReconnect(resetBackoff: Boolean) {
        synchronized(sessionLock) {
            reconnectGeneration++
            nextReconnectAtMs = null
            if (resetBackoff) {
                reconnectBackoff.reset()
                reconnectHostKey = null
            }
        }
    }

    private fun scheduleReconnect(host: TrustedPeer) {
        if (host.endpoint == null) {
            synchronized(sessionLock) {
                reconnectGeneration++
                nextReconnectAtMs = null
                reconnectHostKey = null
            }
            return
        }
        val gen: Long
        val delay: Long
        synchronized(sessionLock) {
            gen = ++reconnectGeneration
            delay = reconnectBackoff.nextDelayMs()
            nextReconnectAtMs = nowMillis() + delay
            reconnectHostKey = host.publicKey
        }
        reconnectScheduler(delay) { onReconnectTimer(gen, host.publicKey) }
    }

    private fun onReconnectTimer(gen: Long, key: PublicKey) {
        synchronized(sessionLock) {
            if (gen != reconnectGeneration) return
            if (reconnectHostKey != key) return
            if (trustStore.get(key) == null) return
            if (state is CompanionState.Connected ||
                state is CompanionState.AwaitingSas ||
                state is CompanionState.Connecting
            ) {
                return
            }
            val next = nextReconnectAtMs
            if (next != null && nowMillis() < next) return
            nextReconnectAtMs = null
        }
        autoReconnect()
    }

    fun sendVideoPacket(packet: VideoPacket) {
        if (state !is CompanionState.Connected || !videoReady) return
        val connection = link ?: return
        val session = encrypted ?: return
        try {
            val encoded = encodeVideoPacket(packet)
            connection.send(session.seal(Frame(FrameKind.VIDEO, encoded)))
        } catch (e: Exception) {
            sessionLost("Mirror Session lost: ${reason(e)}")
        }
    }

    /** Forward a newly posted notification only on a connected trusted session. */
    fun onNotificationPosted(candidate: NotificationCandidate): Boolean {
        val connected = state is CompanionState.Connected
        val payload = notificationPlanner.onPosted(candidate, connected) ?: return false
        if (!connected) return false
        val connection = link ?: return false
        val session = encrypted ?: return false
        return try {
            connection.send(session.seal(Frame(FrameKind.NOTIFICATION, encodeNotification(payload))))
            true
        } catch (e: Exception) {
            sessionLost("Mirror Session lost: ${reason(e)}")
            false
        }
    }

    fun onNotificationRemoved(key: String) {
        notificationPlanner.onRemoved(key)
    }

    fun captureFailed(message: String) {
        fail(message)
    }

    private fun startControlLoop(connection: Link, session: EncryptedSession) {
        val thread = Thread({
            while (true) {
                val active = synchronized(sessionLock) {
                    state is CompanionState.Connected &&
                        link === connection &&
                        encrypted === session
                }
                if (!active) break
                val frame = try {
                    connection.receive(controlReceiveTimeoutMs)
                } catch (e: Exception) {
                    failControlSession(connection, session, "Mirror Session lost: ${reason(e)}")
                    break
                }
                if (frame == null) {
                    try {
                        Thread.sleep(10)
                    } catch (_: InterruptedException) {
                        break
                    }
                    continue
                }
                var revokedKey: PublicKey? = null
                try {
                    synchronized(sessionLock) {
                        if (state !is CompanionState.Connected ||
                            link !== connection ||
                            encrypted !== session
                        ) {
                            return@synchronized
                        }
                        val opened = session.open(frame)
                        when (opened.kind) {
                            FrameKind.CONTROL -> controlInjector.inject(decodeControl(opened.payload))
                            FrameKind.VIDEO_FEEDBACK ->
                                videoCapture.onFeedback(decodeVideoFeedback(opened.payload))
                            FrameKind.TRUST_REVOKE -> {
                                decodeTrustRevoke(opened.payload)
                                revokedKey = (state as? CompanionState.Connected)?.host?.publicKey
                                    ?: throw ProtocolException("unexpected session frame")
                            }
                            else -> throw ProtocolException("unexpected session frame")
                        }
                    }
                } catch (e: Exception) {
                    failControlSession(connection, session, "Mirror Session lost: ${reason(e)}")
                    break
                }
                if (revokedKey != null) {
                    val error = runCatching { removeHostTrust(revokedKey!!) }.exceptionOrNull()
                    if (error != null) {
                        fail("Could not forget desktop: ${reason(error)}")
                    }
                    break
                }
            }
        }, "openmirror-control")
        thread.isDaemon = true
        thread.start()
    }

    private fun failControlSession(connection: Link, session: EncryptedSession, message: String) {
        val active = synchronized(sessionLock) {
            state is CompanionState.Connected &&
                link === connection &&
                encrypted === session
        }
        if (active) sessionLost(message)
    }

    private fun receiveVideoCapability(connection: Link, session: EncryptedSession) {
        val frame = connection.receive(receiveTimeoutMs)
            ?: throw LinkException("Timed out waiting for desktop video capability")
        if (frame.kind != FrameKind.CAPABILITY) {
            throw ProtocolException("unexpected frame while waiting for desktop video capability")
        }
        val opened = session.open(frame)
        val capability = decodeVideoCapability(opened.payload)
        if (!capability.supportsH264()) {
            throw ProtocolException("Desktop does not support H.264 video")
        }
    }

    private fun receiveFrame(connection: Link, expectedKind: FrameKind, what: String): Frame {
        val frame = connection.receive(receiveTimeoutMs)
            ?: throw LinkException("Timed out waiting for $what")
        if (frame.kind != expectedKind) {
            throw ProtocolException("unexpected frame while waiting for $what")
        }
        return frame
    }

    private fun parsePairingPayload(payloadJson: String): PairingPayload? =
        try {
            PairingPayload.decode(payloadJson)
        } catch (e: Exception) {
            fail("Invalid QR pairing payload: ${reason(e)}")
            null
        }

    private fun pairingError(e: Exception): String {
        val message = e.message.orEmpty()
        return if (message.contains("expired", ignoreCase = true)) {
            "QR pairing payload expired. Scan a new QR code."
        } else {
            "Pairing failed: ${reason(e)}"
        }
    }

    private fun reason(e: Throwable): String =
        e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName

    private fun sessionLost(message: String) {
        val host = (state as? CompanionState.Connected)?.host
        resetConnection()
        setState(CompanionState.Failed(message))
        if (host != null && host.endpoint != null) {
            reconnectHostKey = host.publicKey
            scheduleReconnect(host)
        } else {
            cancelScheduledReconnect(resetBackoff = true)
        }
    }

    private fun fail(message: String) {
        cancelScheduledReconnect(resetBackoff = true)
        resetConnection()
        setState(CompanionState.Failed(message))
    }

    private fun resetConnection() {
        videoReady = false
        stopCaptureIfActive()
        val connectionToClose = synchronized(sessionLock) {
            pending = null
            encrypted = null
            linkIsUsb = false
            val current = link
            link = null
            controlInjector.cancel()
            current
        }
        connectionToClose?.let { connection -> runCatching { connection.close() } }
        onSessionEnded()
    }

    private fun startCapture() {
        synchronized(sessionLock) { captureActive = true }
        videoCapture.start()
    }

    private fun stopCaptureIfActive() {
        val shouldStop = synchronized(sessionLock) {
            val active = captureActive
            captureActive = false
            active
        }
        if (shouldStop) videoCapture.stop()
    }

    private fun setState(next: CompanionState) {
        state = next
        listener(next)
    }
}
