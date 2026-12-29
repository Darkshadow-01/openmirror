package com.openmirror.server

import android.os.Build
import android.util.Log
import org.bouncycastle.asn1.x500.X500Name
import org.bouncycastle.cert.jcajce.JcaX509CertificateConverter
import org.bouncycastle.cert.jcajce.JcaX509v3CertificateBuilder
import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.generators.X25519KeyPairGenerator
import org.bouncycastle.crypto.params.X25519KeyGenerationParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import org.bouncycastle.operator.jcajce.JcaContentSignerBuilder
import tech.kwik.core.ConnectionListener
import tech.kwik.core.ConnectionTerminatedEvent
import tech.kwik.core.QuicConnection
import tech.kwik.core.QuicStream
import tech.kwik.core.log.NullLogger
import tech.kwik.core.server.ApplicationProtocolConnection
import tech.kwik.core.server.ApplicationProtocolConnectionFactory
import tech.kwik.core.server.ServerConnectionConfig
import tech.kwik.core.server.ServerConnector
import java.math.BigInteger
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.Certificate
import java.security.spec.ECGenParameterSpec
import java.util.Date
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

/**
 * Phase 2e LAN QUIC server (PHASE_2 §3) on `tech.kwik:kwik` (the Blueprint's
 * Android QUIC stack, pure Java, Java 11 bytecode).
 *
 * Handshake mirrors USB: raw 32-byte X25519 public keys on the handshake
 * stream, HKDF-SHA256 s2d/d2s keys, SAS displayed on-device, TOFU pin via
 * [DesktopTrust]. Until the pin matches, every non-handshake channel is
 * refused. Data channels are dedicated peer-initiated bidirectional QUIC
 * streams identified by a leading [LanChannel] byte; every payload is sealed
 * with the session key ([sealLanPayload]) and carried in the USB-compatible
 * envelope ([buildLanFrame] / [parseControlWire]).
 *
 * Handles streams `0`, `2`, `4`, `5`, `6` plus encrypted video on stream `1`
 * (`QuicVideoFrame` over the gated channel send path) and authorized input
 * control events on channel `3` forwarded to the shell-UID injector through
 * [InjectorBridge] (see [parseLanControlCommand]).
 */
internal class QuicLanServer(
    private val port: Int = LAN_PORT,
    private val trust: DesktopTrust? = null,
    private val displayName: String = "Android",
    private val fileStore: ((FileTransferHeader) -> FileSink?)? = null,
    private val videoCapabilities: VideoCapabilities = VideoCapabilities(emptyList()),
    private val controlSupported: Boolean = true,
) {
    private val running = AtomicBoolean(false)
    @Volatile private var connector: ServerConnector? = null
    @Volatile private var workers: ExecutorService? = null
    @Volatile private var activeSession: Session? = null
    private val incomingFiles = ConcurrentHashMap<Long, FileTransferReceiver>()
    @Volatile private var qrOffer: QrPairingOffer? = null
    private val qrFailedAttempts = AtomicInteger(0)
    private val videoPump = LanVideoPump { frame -> activeSession?.sendVideo(frame) == true }

    var onConnected: ((String, Boolean) -> Unit)? = null
    var onDisconnected: (() -> Unit)? = null
    var onSessionInfo: ((String) -> Unit)? = null
    var onCapabilities: ((Int) -> Unit)? = null
    var onClipboard: ((String) -> Unit)? = null
    var onNotificationReply: ((QuickReply) -> Unit)? = null
    var onHandoffAck: ((HandoffAck) -> Unit)? = null
    var onError: ((Exception) -> Unit)? = null
    /** LAN video encoder bitrate actuator; the USB encoder is never wired here. */
    var onBitrateTarget: ((Int) -> Unit)? = null
    /** Apply authenticated desktop video settings; false rejects without changing encoders. */
    var onVideoSettings: ((VideoSettings) -> Boolean)? = null
    internal val abr = AbrRateController { kbps -> onBitrateTarget?.invoke(kbps) }

    fun start(): Boolean {
        if (Build.VERSION.SDK_INT < 28) {
            Log.w(TAG, "LAN QUIC requires API 28+ (X25519 and kwik ChaCha20)")
            return false
        }
        if (!running.compareAndSet(false, true)) return true
        return try {
            val config = ServerConnectionConfig.builder()
                .maxOpenPeerInitiatedBidirectionalStreams(MAX_STREAMS)
                .maxOpenPeerInitiatedUnidirectionalStreams(0)
                .maxIdleTimeoutInSeconds(30)
                .build()
            val keyStore = generateKeyStore()
            val built = ServerConnector.builder()
                .withPort(port)
                .withKeyStore(keyStore, KEY_ALIAS, KEY_PASSWORD, KEY_EC_CURVE)
                .withConfiguration(config)
                .withLogger(NullLogger())
                .build()
            built.registerApplicationProtocol(LAN_PROTOCOL_ALPN, ConnectionFactory())
            built.start()
            connector = built
            workers = Executors.newFixedThreadPool(MAX_STREAMS) { runnable ->
                Thread(runnable, "lan-quic-worker").apply { isDaemon = true }
            }
            videoPump.start()
            Log.i(TAG, "QUIC listener started on port $port")
            true
        } catch (e: Exception) {
            running.set(false)
            Log.e(TAG, "QUIC start failed: ${e.javaClass.simpleName}: ${e.message}")
            onError?.invoke(e)
            false
        }
    }

    fun stop() {
        if (!running.compareAndSet(true, false)) return
        videoPump.stop()
        activeSession?.close()
        activeSession = null
        try {
            connector?.close()
        } catch (_: Exception) {
        }
        connector = null
        for (receiver in incomingFiles.values) receiver.abort()
        incomingFiles.clear()
        cancelQrPairing()
        workers?.shutdownNow()
        workers = null
        Log.i(TAG, "QUIC listener stopped")
    }

    fun isTrusted(): Boolean = activeSession?.isAuthorized() == true

    /**
     * Enter QR pairing mode from a pasted/scanned `openmirror://pair?...` URI.
     * Single-use, TTL-bound and failed-attempt-limited; SAS pairing stays the
     * fallback once pairing mode exits.
     */
    fun startQrPairing(uri: String): Boolean {
        val offer = QrPairingOffer.parseUri(uri) ?: return false
        if (offer.isExpired(System.currentTimeMillis())) return false
        qrFailedAttempts.set(0)
        qrOffer = offer
        return true
    }

    fun cancelQrPairing() {
        qrOffer = null
        qrFailedAttempts.set(0)
    }

    /** Pin the current LAN peer after explicit SAS confirmation. */
    fun trustCurrentDesktop(): Boolean = activeSession?.trustCurrentDesktop() ?: false

    fun sendVideo(frame: QuicVideoFrame): Boolean =
        activeSession?.sendVideo(frame) == true

    /**
     * Non-blocking encoder-thread entry point: queues only when an authorized
     * session has negotiated video and the desktop has opened stream `1`.
     */
    fun offerVideo(frame: QuicVideoFrame): Boolean {
        if (!validLanVideoFrame(frame)) return false
        val session = activeSession ?: return false
        if (!session.canSendChannel(LanChannel.VIDEO)) return false
        return videoPump.offer(frame)
    }

    fun sendAudio(frame: AudioFrame): Boolean {
        val payload = encodeAudioFrame(frame) ?: return false
        return activeSession?.send(LanChannel.AUDIO, FRAME_TYPE_AUDIO, payload) == true
    }

    fun sendNotification(message: NotificationMessage): Boolean {
        val payload = encodeNotification(message) ?: return false
        return activeSession?.send(LanChannel.NOTIFICATIONS, FRAME_TYPE_NOTIFICATION, payload) == true
    }

    fun sendClipboard(text: String): Boolean {
        val session = activeSession ?: return false
        val payload = encodeClipboardEvent(text) ?: return false
        if (!session.sendClipboard(text, payload)) return false
        return true
    }

    fun sendHandoffAck(ack: HandoffAck): Boolean {
        val payload = encodeHandoffAck(ack) ?: return false
        return activeSession?.writeHandshake(LAN_FRAME_TYPE_HANDOFF_ACK, payload) == true
    }

    /** Stream a local file over the file-transfer channel (blocks until written). */
    fun sendFile(transferId: Long, fileName: String, source: FileSource): Boolean {
        val session = activeSession ?: return false
        val sender = FileTransferSender(source, transferId, fileName)
        val header = sender.header(0) ?: return false
        val headerBytes = encodeFileTransferHeader(header) ?: return false
        if (!session.send(LanChannel.FILE_TRANSFER, FRAME_TYPE_FILE_TRANSFER_HEADER, headerBytes)) {
            return false
        }
        var offset = 0L
        while (true) {
            val chunk = sender.chunkAt(offset) ?: break
            val encoded = encodeFileChunk(chunk) ?: return false
            if (!session.send(LanChannel.FILE_TRANSFER, FRAME_TYPE_FILE_CHUNK, encoded)) return false
            offset += chunk.data.size
        }
        val hash = sender.hashAt(offset) ?: return false
        val encodedHash = encodeFileHashHeader(hash) ?: return false
        return session.send(LanChannel.FILE_TRANSFER, FRAME_TYPE_FILE_HASH, encodedHash)
    }

    private inner class ConnectionFactory : ApplicationProtocolConnectionFactory {
        override fun createConnection(
            protocol: String,
            connection: QuicConnection,
        ): ApplicationProtocolConnection {
            val previous = activeSession
            val session = Session(connection)
            activeSession = session
            previous?.close()
            connection.setConnectionListener(object : ConnectionListener {
                override fun disconnected(event: ConnectionTerminatedEvent) {
                    session.onTransportClosed()
                }
            })
            return object : ApplicationProtocolConnection {
                override fun acceptPeerInitiatedStream(stream: QuicStream) {
                    val pool = workers
                    if (!running.get() || pool == null) {
                        stream.abortReading(ERROR_UNAVAILABLE)
                        return
                    }
                    pool.execute { handleStream(session, stream) }
                }
            }
        }

        override fun maxConcurrentPeerInitiatedBidirectionalStreams(): Int = MAX_STREAMS

        override fun maxConcurrentPeerInitiatedUnidirectionalStreams(): Int = 0
    }

    private fun handleStream(session: Session, stream: QuicStream) {
        try {
            val input = stream.getInputStream()
            val channel = input.read()
            if (channel < 0 || !LanChannel.isValid(channel)) {
                stream.abortReading(ERROR_PROTOCOL)
                return
            }
            if (channel == LanChannel.HANDSHAKE) {
                try {
                    handleHandshake(session, stream)
                } finally {
                    // A closed/failed handshake stream owns the session lifetime;
                    // never leave a stale active session or lanConnected state.
                    session.close()
                }
                return
            }
            if (!session.isAuthorized()) {
                Log.w(TAG, "LAN channel $channel refused before SAS trust")
                stream.abortReading(ERROR_UNAUTHORIZED)
                return
            }
            if (!session.attach(channel, stream)) {
                stream.abortReading(ERROR_PROTOCOL)
                return
            }
            while (running.get()) {
                val body = readLanFrame(input) ?: break
                dispatch(session, channel, body)
            }
        } catch (e: Throwable) {
            Log.w(TAG, "LAN stream failed: ${e.javaClass.simpleName}: ${e.message}")
        }
    }

    private fun handleHandshake(session: Session, stream: QuicStream) {
        val input = stream.getInputStream()
        session.attachHandshake(stream)

        val peerPub = readLanFrame(input) ?: return
        if (peerPub.size != 32) return
        if (Build.VERSION.SDK_INT < 28) {
            Log.w(TAG, "X25519 requires API 28+")
            return
        }
        val generator = X25519KeyPairGenerator()
        generator.init(X25519KeyGenerationParameters(SecureRandom()))
        val keyPair = generator.generateKeyPair()
        val ourPub = (keyPair.public as X25519PublicKeyParameters).encoded
        val agreement = X25519Agreement()
        agreement.init(keyPair.private)
        val secret = ByteArray(32)
        agreement.calculateAgreement(X25519PublicKeyParameters(peerPub, 0), secret, 0)
        session.installKeys(peerPub, secret)

        val sas = computeSasWords(ourPub, peerPub)
        if (!writeRawFrame(stream, ourPub)) return

        val authorized = trust != null && trust.isTrusted(peerPub)
        session.setAuthorized(authorized)
        onConnected?.invoke(sas, authorized)
        Log.i(TAG, "LAN handshake complete, trusted=$authorized")

        val capabilityFrame = readLanFrame(input) ?: return
        if (capabilityFrame.size < 4) return
        val capabilityType = ByteBuffer.wrap(capabilityFrame, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int
        if (capabilityType != FRAME_TYPE_CAPABILITY_NEGOTIATION) return
        val remote = decodeCapabilityNegotiation(capabilityFrame.copyOfRange(4, capabilityFrame.size))
            ?: return
        // Untrusted peers only see the safe default advertisement; stored
        // per-device switches apply after this desktop's pin is confirmed.
        val permissions = if (trust?.isTrusted(peerPub) == true) {
            trust.permissions()
        } else {
            DesktopTrust.DEFAULT_PERMISSIONS
        }
        val local = androidCapabilityNegotiation(
            displayName,
            Build.VERSION.SDK_INT,
            permissions,
            videoSupported = videoCapabilities.codecs.isNotEmpty(),
            controlSupported = controlSupported,
        ) ?: return
        val negotiated = negotiateCapabilities(local, remote) ?: return
        session.setCapabilities(negotiated)
        val encodedLocal = encodeCapabilityNegotiation(local) ?: return
        val capabilityReply = ByteBuffer.allocate(4 + encodedLocal.size)
            .order(ByteOrder.LITTLE_ENDIAN)
            .putInt(FRAME_TYPE_CAPABILITY_NEGOTIATION)
            .put(encodedLocal)
            .array()
        if (!writeRawFrame(stream, capabilityReply)) return
        onCapabilities?.invoke(negotiated)
        val offer = qrOffer
        if (offer != null && !handleQrPairing(session, stream, input, offer, peerPub, ourPub, sas)) {
            return
        }
        // QR proof/ack (or capability negotiation when no QR) completes first;
        // then report the probed codec/quality bounds on plaintext stream 0
        // once the session is authorized. First-pairing sessions resend this
        // report from trustCurrentDesktop after the user confirms the SAS.
        if (session.isAuthorized() &&
            (negotiated and CAPABILITY_VIDEO) != 0 &&
            !sendVideoCapabilities(session)
        ) {
            return
        }
        if (session.isAuthorized()) onSessionInfo?.invoke(remote.displayName)

        while (running.get()) {
            val body = readLanFrame(input) ?: break
            if (body.size < 4) continue
            val frameType = ByteBuffer.wrap(body, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int
            val payload = body.copyOfRange(4, body.size)
            when (frameType) {
                FRAME_TYPE_HEARTBEAT -> {
                    val heartbeat = decodeHeartbeat(payload) ?: continue
                    val reply = encodeHeartbeat(
                        Heartbeat(
                            seq = heartbeat.seq,
                            timestampUs = System.currentTimeMillis() * 1_000L,
                            replyTo = heartbeat.seq,
                        )
                    ) ?: continue
                    session.writeHandshake(FRAME_TYPE_HEARTBEAT, reply)
                }
                LAN_FRAME_TYPE_HANDOFF_ACK -> {
                    val ack = decodeHandoffAck(payload) ?: continue
                    onHandoffAck?.invoke(ack)
                }
                FRAME_TYPE_ABR_FEEDBACK -> {
                    // Stream-0 frames are plaintext inside QUIC TLS: never apply
                    // ABR from an unauthenticated session, and fail closed on
                    // malformed/out-of-range feedback.
                    if (!session.isAuthorized()) continue
                    val feedback = decodeAbrFeedback(payload) ?: continue
                    abr.applyFeedback(feedback)
                }
                FRAME_TYPE_VIDEO_SETTINGS -> {
                    applyVideoSettings(session, payload)
                }
                else -> Unit
            }
        }
    }

    internal fun sendVideoCapabilities(session: Session): Boolean {
        if (!session.isAuthorized()) return false
        if (session.negotiatedCapabilities() and CAPABILITY_VIDEO == 0) return false
        val payload = encodeVideoCapabilities(videoCapabilities) ?: return false
        return session.writeHandshake(FRAME_TYPE_VIDEO_CAPABILITIES, payload)
    }

    internal fun applyVideoSettings(session: Session, payload: ByteArray): Boolean {
        if (!session.isAuthorized()) return false
        if (session.negotiatedCapabilities() and CAPABILITY_VIDEO == 0) return false
        val settings = decodeVideoSettings(payload) ?: return false
        return onVideoSettings?.invoke(settings) == true
    }

    private fun handleQrPairing(
        session: Session,
        stream: QuicStream,
        input: java.io.InputStream,
        offer: QrPairingOffer,
        peerPub: ByteArray,
        ourPub: ByteArray,
        sas: String,
    ): Boolean {
        if (offer.isExpired(System.currentTimeMillis())) {
            cancelQrPairing()
            return false
        }
        if (!MessageDigest.isEqual(offer.desktopPublic, peerPub)) return failQrAttempt()
        val proof = offer.proofFor(ourPub) ?: return failQrAttempt()
        val proofFrame = ByteBuffer.allocate(4 + proof.size)
            .order(ByteOrder.LITTLE_ENDIAN)
            .putInt(FRAME_TYPE_PAIRING_PROOF)
            .put(proof)
            .array()
        if (!writeRawFrame(stream, proofFrame)) return failQrAttempt()
        val reply = readLanFrame(input) ?: return failQrAttempt()
        if (reply.size < 4) return failQrAttempt()
        val frameType = ByteBuffer.wrap(reply, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int
        val payload = reply.copyOfRange(4, reply.size)
        if (frameType != FRAME_TYPE_PAIRING_ACK || !pairingAckValid(payload)) {
            return failQrAttempt()
        }
        // Single-use success: pin the desktop identity and authorize LAN data.
        qrOffer = null
        qrFailedAttempts.set(0)
        trust?.trust(peerPub)
        session.setAuthorized(true)
        onConnected?.invoke(sas, true)
        return true
    }

    private fun failQrAttempt(): Boolean {
        if (qrFailedAttempts.incrementAndGet() >= QR_PAIRING_MAX_FAILED_ATTEMPTS) {
            cancelQrPairing()
        }
        return false
    }

    private fun dispatch(session: Session, channel: Int, body: ByteArray) {
        if (body.size < 4) return
        if (!session.isAuthorized()) return
        val frameType = ByteBuffer.wrap(body, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int
        val wire = parseControlWire(body, frameType) ?: return
        if (wire.streamId != channel) return
        if (wire.epoch != 0) return
        if (!session.canUse(channel)) return
        if (!session.inboundAllowed(channel)) return
        val key = session.inboundKey() ?: return
        if (session.isReplay(channel, wire.seq)) return
        val plaintext = openLanPayload(
            key, wire.epoch, wire.seq, channel, wire.ciphertext + wire.tag
        ) ?: return
        session.commitSeq(channel, wire.seq)

        when (channel) {
            LanChannel.CONTROL -> {
                val command = parseLanControlCommand(
                    authorized = session.isAuthorized(),
                    capabilities = session.negotiatedCapabilities(),
                    epoch = wire.epoch,
                    frameType = frameType,
                    plaintext = plaintext,
                ) ?: return
                if (!InjectorBridge.send(command)) {
                    Log.w(TAG, "LAN control event not delivered: injector unavailable or send failed")
                }
            }
            LanChannel.CLIPBOARD -> {
                if (frameType != FRAME_TYPE_CONTROL_EVENT) return
                val text = parseClipboardEvent(plaintext) ?: return
                if (session.acceptClipboard(text)) onClipboard?.invoke(text)
            }
            LanChannel.NOTIFICATIONS -> {
                if (frameType != FRAME_TYPE_NOTIFICATION_REPLY) return
                val reply = decodeQuickReply(plaintext) ?: return
                onNotificationReply?.invoke(reply)
            }
            LanChannel.FILE_TRANSFER -> handleFileFrame(session, frameType, plaintext)
            else -> Unit
        }
    }

    private fun handleFileFrame(session: Session, frameType: Int, payload: ByteArray) {
        when (frameType) {
            FRAME_TYPE_FILE_TRANSFER_HEADER -> {
                val header = decodeFileTransferHeader(payload) ?: return
                if (incomingFiles.containsKey(header.transferId)) return
                val sink = fileStore?.invoke(header) ?: return
                val receiver = FileTransferReceiver(sink)
                if (!receiver.start(header)) {
                    sink.abort()
                    return
                }
                incomingFiles[header.transferId] = receiver
                val resume = receiver.resumeMessage() ?: return
                val encoded = encodeFileResume(resume) ?: return
                session.send(LanChannel.FILE_TRANSFER, FRAME_TYPE_FILE_RESUME, encoded)
            }
            FRAME_TYPE_FILE_CHUNK -> {
                val chunk = decodeFileChunk(payload) ?: return
                val receiver = incomingFiles[chunk.transferId] ?: return
                if (!receiver.onChunk(chunk)) {
                    receiver.abort()
                    incomingFiles.remove(chunk.transferId)
                }
            }
            FRAME_TYPE_FILE_HASH -> {
                val hash = decodeFileHashHeader(payload) ?: return
                val receiver = incomingFiles[hash.transferId] ?: return
                if (!receiver.onHash(hash)) {
                    receiver.abort()
                    incomingFiles.remove(hash.transferId)
                    return
                }
                if (!receiver.isComplete()) return
                val ok = receiver.finish()
                incomingFiles.remove(hash.transferId)
                if (ok) session.send(LanChannel.FILE_TRANSFER, FRAME_TYPE_FILE_HASH, payload)
            }
        }
    }

    internal inner class Session(private val connection: QuicConnection) {
        @Volatile private var s2dKey: ByteArray? = null
        @Volatile private var d2sKey: ByteArray? = null
        @Volatile private var peerPubKey: ByteArray? = null
        @Volatile private var authorized = false
        @Volatile private var capabilities = 0
        @Volatile private var handshakeStream: QuicStream? = null
        private val streams = ConcurrentHashMap<Int, QuicStream>()
        private val writers = ConcurrentHashMap<Int, (ByteArray) -> Boolean>()
        private val sendSeq = ConcurrentHashMap<Int, AtomicLong>()
        private val replayWindow = LanReplayWindow()
        private val echoGuard = ClipboardEchoGuard()
        private val closed = AtomicBoolean(false)

        fun installKeys(peer: ByteArray, secret: ByteArray) {
            peerPubKey = peer
            s2dKey = hkdfSha256(SESSION_SALT, secret, "openmirror-v1-s2d-enc".toByteArray(), 32)
            d2sKey = hkdfSha256(SESSION_SALT, secret, "openmirror-v1-d2s-enc".toByteArray(), 32)
        }

        fun attachHandshake(stream: QuicStream) {
            handshakeStream = stream
        }

        fun attach(channel: Int, stream: QuicStream): Boolean {
            if (!canUse(channel)) return false
            return streams.putIfAbsent(channel, stream) == null
        }

        /** Test seam replacing a QUIC stream with a byte sink. */
        fun attachWriter(channel: Int, writer: (ByteArray) -> Boolean): Boolean {
            if (!canUse(channel)) return false
            return writers.putIfAbsent(channel, writer) == null
        }

        fun canSendChannel(channel: Int): Boolean =
            authorized && canUse(channel) && localAllows(channel) &&
                (streams.containsKey(channel) || writers.containsKey(channel))

        fun isAuthorized(): Boolean = authorized

        @Synchronized
        fun setAuthorized(value: Boolean) {
            val becameAuthorized = value && !authorized
            authorized = value
            if (becameAuthorized) abr.reset()
        }

        fun setCapabilities(mask: Int) {
            capabilities = mask
        }

        fun negotiatedCapabilities(): Int = capabilities

        fun inboundKey(): ByteArray? = d2sKey

        fun trustCurrentDesktop(): Boolean {
            val peer = peerPubKey ?: return false
            val store = trust ?: return false
            store.trust(peer)
            setAuthorized(true)
            // #101: first-pairing capability reports are withheld until trust;
            // send them now so the desktop can apply persisted video prefs.
            sendVideoCapabilities(this)
            return true
        }

        private fun channelCapability(channel: Int): Int = when (channel) {
            LanChannel.VIDEO -> CAPABILITY_VIDEO
            LanChannel.AUDIO -> CAPABILITY_AUDIO
            LanChannel.CONTROL -> CAPABILITY_CONTROL
            LanChannel.CLIPBOARD -> CAPABILITY_CLIPBOARD
            LanChannel.NOTIFICATIONS -> CAPABILITY_NOTIFICATIONS
            LanChannel.FILE_TRANSFER -> CAPABILITY_FILE_TRANSFER
            else -> 0
        }

        private fun localAllows(channel: Int): Boolean {
            val capability = channelCapability(channel)
            if (capability == 0) return false
            if (capability == CAPABILITY_CONTROL && !controlSupported) return false
            // Tests without a trust store exercise negotiation/transport only.
            return trust == null || trust.allows(peerPubKey, capability)
        }

        fun canUse(channel: Int): Boolean {
            if (channel == LanChannel.HANDSHAKE) return true
            val bit = channelCapability(channel)
            if (bit == 0) return false
            return capabilities and bit != 0
        }

        /** Inbound channels also require this paired desktop's local switch. */
        fun inboundAllowed(channel: Int): Boolean {
            val capability = channelCapability(channel)
            if (capability == 0) return false
            if (capability == CAPABILITY_CONTROL && !controlSupported) return false
            return authorized && trust?.allows(peerPubKey, capability) == true
        }

        fun isReplay(channel: Int, seq: Long): Boolean = replayWindow.isReplay(channel, seq)

        fun commitSeq(channel: Int, seq: Long) = replayWindow.commit(channel, seq)

        fun acceptClipboard(text: String): Boolean = echoGuard.acceptRemote(text)

        fun sendClipboard(text: String, payload: ByteArray): Boolean {
            if (!echoGuard.shouldSend(text)) return false
            return send(LanChannel.CLIPBOARD, FRAME_TYPE_CONTROL_EVENT, payload)
        }

        fun sendVideo(frame: QuicVideoFrame): Boolean {
            val payload = encodeLanVideoFrame(frame) ?: return false
            return send(LanChannel.VIDEO, FRAME_TYPE_VIDEO, payload)
        }

        fun send(channel: Int, frameType: Int, payload: ByteArray): Boolean {
            if (!authorized) return false
            if (!canUse(channel)) return false
            if (!localAllows(channel)) return false
            val writer = writers[channel]
            val stream = streams[channel]
            if (writer == null && stream == null) return false
            val key = s2dKey ?: return false
            val seq = sendSeq.getOrPut(channel) { AtomicLong(0) }.getAndIncrement()
            val sealed = sealLanPayload(key, 0, seq, channel, payload) ?: return false
            val frame = buildLanFrame(frameType, 0, seq, channel, sealed) ?: return false
            return if (writer != null) writer(frame) else writeFrame(stream!!, frame)
        }

        fun writeHandshake(frameType: Int, payload: ByteArray): Boolean {
            val stream = handshakeStream ?: return false
            val body = ByteBuffer.allocate(4 + payload.size)
                .order(ByteOrder.LITTLE_ENDIAN)
                .putInt(frameType)
                .put(payload)
                .array()
            return writeFrame(stream, body)
        }

        fun close() {
            if (!closed.compareAndSet(false, true)) return
            cleanup()
            try {
                connection.close()
            } catch (_: Exception) {
            }
            onSessionEnded(this)
        }

        fun onTransportClosed() {
            if (!closed.compareAndSet(false, true)) return
            cleanup()
            onSessionEnded(this)
        }

        private fun cleanup() {
            streams.clear()
            writers.clear()
            handshakeStream = null
            InjectorBridge.resetInputMode()
        }
    }

    private fun onSessionEnded(session: Session) {
        val wasActive = activeSession === session
        if (wasActive) activeSession = null
        if (wasActive && running.get()) onDisconnected?.invoke()
    }

    private fun writeFrame(stream: QuicStream, frame: ByteArray): Boolean =
        writeRawFrame(stream, frame)

    private fun writeRawFrame(stream: QuicStream, frame: ByteArray): Boolean = synchronized(stream) {
        try {
            writeLanFrame(stream.getOutputStream(), frame)
        } catch (_: Exception) {
            false
        }
    }

    private fun generateKeyStore(): KeyStore {
        val generator = KeyPairGenerator.getInstance("EC")
        generator.initialize(ECGenParameterSpec(KEY_EC_CURVE))
        val keyPair = generator.generateKeyPair()
        val now = System.currentTimeMillis()
        val name = X500Name("CN=OpenMirror Android")
        val certificateBuilder = JcaX509v3CertificateBuilder(
            name,
            BigInteger.valueOf(now),
            Date(now - DAY_MS),
            Date(now + 3650L * DAY_MS),
            name,
            keyPair.public,
        )
        val signer = JcaContentSignerBuilder("SHA256withECDSA").build(keyPair.private)
        val certificate = JcaX509CertificateConverter().getCertificate(certificateBuilder.build(signer))
        val keyStore = KeyStore.getInstance("PKCS12")
        keyStore.load(null, null)
        keyStore.setKeyEntry(
            KEY_ALIAS,
            keyPair.private,
            KEY_PASSWORD,
            arrayOf<Certificate>(certificate),
        )
        return keyStore
    }

    companion object {
        private const val TAG = "OpenMirrorLan"
        private const val MAX_STREAMS = 16
        private const val KEY_ALIAS = "server"
        // agent15 infers the curve from ECParameterSpec.toString(), which has no
        // curve name on Android Conscrypt; pass it explicitly to kwik instead.
        private const val KEY_EC_CURVE = "secp256r1"
        private val KEY_PASSWORD = "openmirror".toCharArray()
        private val SESSION_SALT = "openmirror-v1".toByteArray()
        private const val DAY_MS = 24L * 60 * 60 * 1000

        // Application error codes for stream aborts (device-local).
        private const val ERROR_UNAVAILABLE = 1L
        private const val ERROR_PROTOCOL = 2L
        private const val ERROR_UNAUTHORIZED = 3L
    }
}
