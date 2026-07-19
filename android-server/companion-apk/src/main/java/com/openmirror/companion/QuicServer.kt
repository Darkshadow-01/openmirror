package com.openmirror.companion

import android.util.Log
import java.io.InputStream
import java.io.OutputStream
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.SecureRandom
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Date
import java.util.concurrent.atomic.AtomicLong
import javax.net.ssl.KeyManagerFactory
import tech.kwik.core.QuicConnection
import tech.kwik.core.QuicStream
import tech.kwik.core.server.ApplicationProtocolConnection
import tech.kwik.core.server.ApplicationProtocolConnectionFactory
import tech.kwik.core.server.ServerConnector

/**
 * QUIC server for WiFi mirroring.
 * Uses kwik library (tech.kwik:kwik) for the QUIC protocol.
 * Sends bincode-encoded Frame structs matching the Rust wire protocol.
 * Performs X25519 E2E encryption handshake after QUIC connection.
 */
class MirrorQuicServer(private val port: Int) {
    private var connector: ServerConnector? = null
    @Volatile private var running = false
    private val frameSeq = AtomicLong(0)

    // E2E encryption state (established during handshake)
    @Volatile private var txKey: ByteArray? = null
    @Volatile private var rxKey: ByteArray? = null
    @Volatile private var sas: String? = null

    @Volatile private var currentVideoOutputStream: OutputStream? = null

    fun start() {
        try {
            val keyPair = KeyStoreHelper.loadOrGenerate() ?: run {
                Log.w(TAG, "Keystore unavailable, generating ephemeral keypair")
                val keyPairGen = KeyPairGenerator.getInstance("EC")
                keyPairGen.initialize(ECGenParameterSpec("secp256r1"))
                keyPairGen.generateKeyPair()
            }

            val cert = generateSelfSignedCert(keyPair.public, keyPair.private)

            val keyStore = KeyStore.getInstance(KeyStore.getDefaultType())
            keyStore.load(null, null)
            keyStore.setKeyEntry("server", keyPair.private, charArrayOf(), arrayOf(cert))

            val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
            kmf.init(keyStore, charArrayOf())

            connector = ServerConnector.builder()
                .withPort(port)
                .withKeyStore(keyStore, "server", charArrayOf())
                .build()

            connector?.registerApplicationProtocol("openmirror", MirrorProtocolFactory())

            running = true
            connector?.start()
            Log.i(TAG, "QUIC server started on port $port")
        } catch (e: Exception) {
            Log.e(TAG, "Failed to start QUIC server", e)
        }
    }

    fun stop() {
        running = false
        try {
            connector?.close()
        } catch (e: Exception) {
            Log.w(TAG, "Error closing QUIC server", e)
        }
        connector = null
        currentVideoOutputStream = null
        txKey = null
        rxKey = null
        Log.i(TAG, "QUIC server stopped")
    }

    fun sendVideoFrame(frame: ByteArray) {
        sendVideoFrame(frame, 0, 0, false, System.currentTimeMillis() * 1000)
    }

    fun sendVideoFrame(
        frame: ByteArray,
        width: Int,
        height: Int,
        isKeyframe: Boolean,
        timestampUs: Long
    ) {
        val os = currentVideoOutputStream ?: return
        val key = txKey
        if (key == null) {
            Log.w(TAG, "sendVideoFrame: encryption key not established")
            return
        }

        try {
            val seq = frameSeq.getAndIncrement()
            val encrypted = CryptoHelper.encrypt(key, seq, 1, CryptoHelper.VIDEO_AAD.toByteArray(), frame)
            val wireFrame = buildEncryptedVideoFrame(seq, timestampUs, 1, width, height, isKeyframe, encrypted)
            os.write(wireFrame)
            os.flush()
        } catch (e: Exception) {
            Log.e(TAG, "Send frame error", e)
        }
    }

    var onBitrateHint: ((Int) -> Unit)? = null

    private inner class MirrorProtocolFactory : ApplicationProtocolConnectionFactory {
        override fun createConnection(protocol: String, quicConnection: QuicConnection): ApplicationProtocolConnection {
            return MirrorProtocolConnection(quicConnection)
        }
    }

    private inner class MirrorProtocolConnection(private val quicConnection: QuicConnection) : ApplicationProtocolConnection {
        override fun acceptPeerInitiatedStream(stream: QuicStream) {
            if (!running) return
            val streamId = stream.getStreamId()
            Thread({
                try {
                    if (stream.isUnidirectional) {
                        // Client→Server uni stream = control events
                        handleControlStream(stream)
                    } else if (stream.isBidirectional) {
                        when (streamId) {
                            1 ->                         handleHandshakeStream(stream, quicConnection)
                            3 -> handleHeartbeatStream(stream)
                            else -> Log.w(TAG, "Unexpected bi stream id: $streamId")
                        }
                    }
                } catch (e: Exception) {
                    if (running) Log.e(TAG, "Stream handling error", e)
                }
            }, "quic-stream-$streamId").apply { isDaemon = true; start() }
        }
    }

    private fun handleControlStream(stream: QuicStream) {
        val input = stream.inputStream
        while (running) {
            val lenBuf = readExactly(input, 4) ?: break
            val frameLen = ByteBuffer.wrap(lenBuf).order(ByteOrder.LITTLE_ENDIAN).int
            if (frameLen < 0 || frameLen > 4 * 1024 * 1024) {
                Log.w(TAG, "Invalid control frame length: $frameLen")
                break
            }
            val frameData = readExactly(input, frameLen) ?: break
            handleControlEvent(frameData)
        }
    }

    private fun handleHandshakeStream(stream: QuicStream, quicConnection: QuicConnection) {
        try {
            val input = stream.inputStream
            val output = stream.outputStream

            // Generate X25519 keypair
            val localKp = CryptoHelper.generateKeyPair()
            val localPub = localKp.publicKey

            // Send: [4B LE len=32][32B pubkey]
            val lenBuf = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN)
            lenBuf.putInt(CryptoHelper.PUBKEY_LEN)
            output.write(lenBuf.array())
            output.write(localPub)
            output.flush()

            // Read: [4B LE len=32][32B pubkey]
            val peerLenBuf = readExactly(input, 4) ?: return
            val peerLen = ByteBuffer.wrap(peerLenBuf).order(ByteOrder.LITTLE_ENDIAN).int
            if (peerLen != CryptoHelper.PUBKEY_LEN) {
                Log.e(TAG, "Unexpected peer pubkey length: $peerLen")
                return
            }
            val peerPub = readExactly(input, peerLen) ?: return

            // Derive session keys via ECDH + HKDF
            val sharedSecret = CryptoHelper.computeSharedSecret(localKp.privateKey, peerPub)
            val (d2sKey, s2dKey) = CryptoHelper.deriveSessionKeys(sharedSecret)

            txKey = s2dKey
            rxKey = d2sKey

            val localFp = CryptoHelper.computeFingerprint(localPub)
            val peerFp = CryptoHelper.computeFingerprint(peerPub)
            val combinedFp = CryptoHelper.computeCombinedFingerprint(localFp, peerFp)
            sas = CryptoHelper.fingerprintToSas(combinedFp)
            Log.i(TAG, "E2E handshake complete, SAS: $sas")

            // Now create video stream (server→client uni) after handshake
            val videoStream = quicConnection.createStream(false)
            currentVideoOutputStream = videoStream.outputStream
            Log.i(TAG, "Video stream created")
        } catch (e: Exception) {
            Log.e(TAG, "Handshake error", e)
        }
    }

    private fun handleHeartbeatStream(stream: QuicStream) {
        val input = stream.inputStream
        try {
            while (running) {
                val data = readExactly(input, 5) ?: break
                val type = data[0]
                if (type == 0x01.toByte()) {
                    val bitrateBps = ByteBuffer.wrap(data, 1, 4).order(ByteOrder.LITTLE_ENDIAN).int
                    if (bitrateBps > 0) {
                        Log.d(TAG, "Bitrate hint: ${bitrateBps / 1000}kbps")
                        onBitrateHint?.invoke(bitrateBps)
                    }
                }
            }
        } catch (e: InterruptedException) {
            // Normal shutdown
        } catch (e: Exception) {
            if (running) Log.e(TAG, "Heartbeat reader error", e)
        }
    }

    private fun handleControlEvent(frameBytes: ByteArray) {
        try {
            val decoded = FrameCodec.decodeFrame(frameBytes)
            if (decoded is FrameCodec.DecodedFrame.Frame) {
                when (val payload = decoded.payload) {
                    is FrameCodec.DecodedFrame.Payload.Control -> {
                        when (val event = payload.event) {
                            is FrameCodec.DecodedFrame.ControlEvent.Touch -> {
                                InputInjector.injectTouch(event.action.toInt(), event.x, event.y)
                            }
                            is FrameCodec.DecodedFrame.ControlEvent.Key -> {
                                InputInjector.injectKey(event.keycode, event.action.toInt())
                            }
                            is FrameCodec.DecodedFrame.ControlEvent.Scroll -> {
                                InputInjector.injectScroll(event.hscroll, event.vscroll)
                            }
                        }
                    }
                    else -> Log.w(TAG, "Unexpected payload type in control frame")
                }
            }
        } catch (e: Exception) {
            Log.e(TAG, "Failed to decode control frame", e)
        }
    }

    private fun readExactly(input: InputStream, count: Int): ByteArray? {
        val buf = ByteArray(count)
        var offset = 0
        while (offset < count) {
            val read = input.read(buf, offset, count - offset)
            if (read <= 0) return null
            offset += read
        }
        return buf
    }

    private fun buildEncryptedVideoFrame(
        seq: Long,
        timestampUs: Long,
        streamId: Int,
        width: Int,
        height: Int,
        isKeyframe: Boolean,
        encrypted: CryptoHelper.EncryptedData
    ): ByteArray {
        val totalSize = 21 + 1 + 8 + 8 + 1 + 1 + 4 + 4 + 4 + encrypted.data.size + 16
        val buf = ByteBuffer.allocate(totalSize).order(ByteOrder.LITTLE_ENDIAN)

        buf.put(FrameCodec.FT_VIDEO)
        buf.putLong(seq)
        buf.putLong(timestampUs)
        buf.putInt(streamId)

        buf.put(FrameCodec.FP_VIDEO)

        buf.putLong(seq)
        buf.putLong(timestampUs)
        buf.put(FrameCodec.CODEC_H264)
        buf.put(if (isKeyframe) 1.toByte() else 0.toByte())
        buf.putInt(width)
        buf.putInt(height)

        buf.putInt(encrypted.data.size)
        buf.put(encrypted.data)
        buf.put(encrypted.tag)

        val payload = buf.array()
        return wrapWithLengthPrefix(payload)
    }

    private fun wrapWithLengthPrefix(payload: ByteArray): ByteArray {
        val wire = ByteArray(4 + payload.size)
        wire[0] = (payload.size and 0xFF).toByte()
        wire[1] = ((payload.size shr 8) and 0xFF).toByte()
        wire[2] = ((payload.size shr 16) and 0xFF).toByte()
        wire[3] = ((payload.size shr 24) and 0xFF).toByte()
        System.arraycopy(payload, 0, wire, 4, payload.size)
        return wire
    }

    private fun generateSelfSignedCert(
        publicKey: java.security.PublicKey,
        privateKey: PrivateKey
    ): X509Certificate {
        val bcProvider = org.bouncycastle.jce.provider.BouncyCastleProvider()

        val signer = org.bouncycastle.operator.jcajce.JcaContentSignerBuilder("SHA256withECDSA")
            .setProvider(bcProvider)
            .build(privateKey)

        val builder = org.bouncycastle.cert.jcajce.JcaX509v3CertificateBuilder(
            org.bouncycastle.asn1.x500.X500Name("CN=openmirror.local"),
            java.math.BigInteger.valueOf(System.currentTimeMillis()),
            Date(),
            Date(System.currentTimeMillis() + 365L * 24 * 60 * 60 * 1000),
            org.bouncycastle.asn1.x500.X500Name("CN=openmirror.local"),
            publicKey
        )

        val holder = builder.build(signer)

        return org.bouncycastle.cert.jcajce.JcaX509CertificateConverter()
            .setProvider(bcProvider)
            .getCertificate(holder)
    }

    companion object {
        private const val TAG = "MirrorQuicServer"
    }
}
