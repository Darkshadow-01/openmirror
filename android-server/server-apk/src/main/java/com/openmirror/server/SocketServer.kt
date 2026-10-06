package com.openmirror.server

import android.os.Build
import android.util.Log
import java.io.IOException
import java.io.OutputStream
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.spec.X509EncodedKeySpec
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

class SocketServer(private val port: Int = 7100) {

    private var serverSocket: ServerSocket? = null
    @Volatile private var clientSocket: Socket? = null
    private val running = AtomicBoolean(false)
    private var frameCount = 0L
    private val writeQueue = LinkedBlockingQueue<ByteArray>(128)
    @Volatile private var awaitingKeyframe = false
    @Volatile private var sessionKey: ByteArray? = null
    @Volatile private var controlKey: ByteArray? = null
    @Volatile private var sharedSecret: ByteArray? = null
    @Volatile private var epoch: Int = 0
    @Volatile private var prevSessionKey: ByteArray? = null
    @Volatile private var prevControlKey: ByteArray? = null
    @Volatile private var lastControlSeq: Long = -1
    @Volatile private var lastControlEpoch: Int = -1

    fun start() {
        running.set(true)
        serverSocket = ServerSocket(port, 1)
        Log.i(TAG, "ServerSocket listening on port $port")

        Thread({
            while (running.get()) {
                try {
                    val buf = writeQueue.take()
                    val out = getOutputStream() ?: continue
                    out.write(buf)
                    out.flush()
                    frameCount++
                    if (frameCount % 100 == 1L) {
                        Log.i(TAG, "sendFrame: sent $frameCount frames")
                    }
                } catch (_: InterruptedException) {
                    break
                } catch (e: Throwable) {
                    Log.e(TAG, "write failed: ${e.javaClass.simpleName}: ${e.message}")
                    clientSocket = null
                }
            }
            Log.i(TAG, "Writer thread exiting")
        }, "socket-writer").apply { isDaemon = true; start() }

        Thread {
            while (running.get()) {
                try {
                    Log.i(TAG, "Waiting for accept...")
                    val socket = serverSocket!!.accept()
                    clientSocket = socket
                    awaitingKeyframe = true
                    sessionKey = null
                    controlKey = null
                    sharedSecret = null
                    epoch = 0
                    prevSessionKey = null
                    prevControlKey = null
                    lastControlSeq = -1
                    lastControlEpoch = -1
                    Log.i(TAG, "Client connected: ${socket.remoteSocketAddress}")

                    val sas = performHandshake(socket)
                    if (sas == null) {
                        Log.e(TAG, "Handshake failed, closing")
                        socket.close()
                        clientSocket = null
                        continue
                    }

                    onConnected?.invoke(sas)
                    handleClientInput(socket)
                    Log.i(TAG, "Client handler exiting")
                } catch (e: IOException) {
                    Log.e(TAG, "Socket error: ${e.message}")
                    if (running.get()) {
                        onError?.invoke(e)
                    }
                }
            }
            Log.i(TAG, "Accept thread exiting, calling stop()")
            stop()
        }.apply { isDaemon = true }.start()
    }

    /**
     * Read incoming frames from desktop and handle control events.
     * Wire format: [4B LE total_len][frame data (total_len bytes)]
     * Frame data: [4B LE frame_type][8B LE seq][4B LE stream_id]...
     * For control (frame_type=0x03): [...][4B LE ciphertext_len][ciphertext][16B tag]
     */
    private fun handleClientInput(socket: Socket) {
        val input = socket.getInputStream()
        val lenBuf = ByteArray(4)

        while (running.get()) {
            // Read 4-byte length prefix
            if (!readExactFromInput(input, lenBuf, 0, 4)) {
                Log.i(TAG, "Client disconnected (EOF on length)")
                clientSocket = null
                sessionKey = null
                controlKey = null
                sharedSecret = null
                onDisconnected?.invoke()
                return
            }

            val totalLen = ByteBuffer.wrap(lenBuf).order(ByteOrder.LITTLE_ENDIAN).int
            if (totalLen < 16 || totalLen > 4 * 1024 * 1024) {
                Log.e(TAG, "Invalid frame length: $totalLen")
                break
            }

            // Read frame data
            val frameData = ByteArray(totalLen)
            if (!readExactFromInput(input, frameData, 0, totalLen)) {
                Log.i(TAG, "Client disconnected (EOF on frame)")
                clientSocket = null
                sessionKey = null
                controlKey = null
                sharedSecret = null
                onDisconnected?.invoke()
                return
            }

            // Parse frame header: [4B frame_type][8B seq][4B stream_id]
            if (frameData.size < 16) continue
            val frameType = ByteBuffer.wrap(frameData, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int

            if (frameType == 0x03) {
                // Control event frame
                handleControlFrame(frameData)
            }
            // else: unknown frame type, ignore
        }
    }

    /**
     * Parse and handle an encrypted control event frame.
     * Wire format: [4B frame_type][4B epoch][8B seq][4B stream_id][4B ciphertext_len][ciphertext][16B tag]
     */
    private fun handleControlFrame(frameData: ByteArray) {
        try {
            val buf = ByteBuffer.wrap(frameData).order(ByteOrder.LITTLE_ENDIAN)
            val frameType = buf.int
            if (frameType != 0x03) {
                Log.w(TAG, "Unexpected control frame type: $frameType")
                return
            }
            val frameEpoch = buf.int
            val seq = buf.long

            // Replay protection: reject duplicate or out-of-order within same epoch
            if (frameEpoch == lastControlEpoch && seq <= lastControlSeq) {
                Log.w(TAG, "Replay attack detected: epoch=$frameEpoch seq=$seq <= lastSeq=$lastControlSeq")
                return
            }
            lastControlEpoch = frameEpoch
            lastControlSeq = seq

            val streamId = buf.int
            val cipherLen = buf.int
            if (cipherLen < 16) return
            val ciphertext = ByteArray(cipherLen - 16)
            buf.get(ciphertext)
            val tag = ByteArray(16)
            buf.get(tag)

            val plaintext = decryptWithEpoch(frameEpoch, seq, streamId, ciphertext, tag)
            if (plaintext != null) {
                dispatchControlEvent(plaintext)
            }
        } catch (e: Exception) {
            Log.e(TAG, "Control frame decrypt/parse failed: ${e.message}")
        }
    }

    private fun decryptWithEpoch(frameEpoch: Int, seq: Long, streamId: Int, ciphertext: ByteArray, tag: ByteArray): ByteArray? {
        val currentEpoch = epoch
        val key: ByteArray
        val ep: Int
        val aadBytes: ByteArray
        when {
            streamId == 2 -> { // control stream
                when {
                    frameEpoch == currentEpoch -> {
                        key = controlKey ?: run { Log.w(TAG, "No control key"); return null }
                        ep = currentEpoch
                    }
                    frameEpoch == currentEpoch - 1 && prevControlKey != null -> {
                        key = prevControlKey!!
                        ep = frameEpoch
                    }
                    else -> {
                        Log.w(TAG, "Unknown control epoch: $frameEpoch (current=$currentEpoch)")
                        return null
                    }
                }
                aadBytes = CONTROL_AAD
            }
            else -> { // video stream — shouldn't arrive here but handle gracefully
                when {
                    frameEpoch == currentEpoch -> {
                        key = sessionKey ?: return null
                        ep = currentEpoch
                    }
                    frameEpoch == currentEpoch - 1 && prevSessionKey != null -> {
                        key = prevSessionKey!!
                        ep = frameEpoch
                    }
                    else -> return null
                }
                aadBytes = AAD
            }
        }

        return try {
            val nonce = buildNonce(ep, seq, streamId)
            val cipher = Cipher.getInstance("ChaCha20-Poly1305")
            val keySpec = SecretKeySpec(key, "ChaCha20-Poly1305")
            val ivSpec = IvParameterSpec(nonce)
            cipher.init(Cipher.DECRYPT_MODE, keySpec, ivSpec)
            cipher.updateAAD(aadBytes)
            cipher.doFinal(ciphertext + tag)
        } catch (e: Exception) {
            Log.e(TAG, "Decrypt failed: epoch=$frameEpoch seq=$seq: ${e.message}")
            null
        }
    }

    private fun buildNonce(epoch: Int, seq: Long, streamId: Int): ByteArray {
        val nonce = ByteArray(12)
        nonce[0] = (epoch shr 24).toByte()
        nonce[1] = (epoch shr 16).toByte()
        nonce[2] = (epoch shr 8).toByte()
        nonce[3] = epoch.toByte()
        nonce[4] = (streamId shr 24).toByte()
        nonce[5] = (streamId shr 16).toByte()
        nonce[6] = (streamId shr 8).toByte()
        nonce[7] = streamId.toByte()
        nonce[8] = (seq shr 24).toByte()
        nonce[9] = (seq shr 16).toByte()
        nonce[10] = (seq shr 8).toByte()
        nonce[11] = seq.toByte()
        return nonce
    }

    /**
     * Dispatch a deserialized control event to the input injector.
     * Bincode format: [4B variant tag] + variant data
     * 0=Touch, 1=Key, 2=Scroll, 3=Text, 4=Rotate, 5=Rekey
     */
    private fun dispatchControlEvent(data: ByteArray) {
        if (data.size < 4) return
        val variant = ByteBuffer.wrap(data, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int

        when (variant) {
            0 -> { // Touch
                if (data.size < 28) return
                val action = ByteBuffer.wrap(data, 8, 4).order(ByteOrder.LITTLE_ENDIAN).int
                val x = ByteBuffer.wrap(data, 12, 4).order(ByteOrder.LITTLE_ENDIAN).float
                val y = ByteBuffer.wrap(data, 16, 4).order(ByteOrder.LITTLE_ENDIAN).float
                InputInjector.injectTouch(action, x, y)
            }
            1 -> { // Key
                if (data.size < 12) return
                val keycode = ByteBuffer.wrap(data, 4, 4).order(ByteOrder.LITTLE_ENDIAN).int
                val action = ByteBuffer.wrap(data, 8, 4).order(ByteOrder.LITTLE_ENDIAN).int
                InputInjector.injectKey(keycode, action)
            }
            2 -> { // Scroll
                if (data.size < 16) return
                val hscroll = ByteBuffer.wrap(data, 4, 4).order(ByteOrder.LITTLE_ENDIAN).float
                val vscroll = ByteBuffer.wrap(data, 8, 4).order(ByteOrder.LITTLE_ENDIAN).float
                InputInjector.injectScroll(hscroll, vscroll)
            }
            5 -> { // Rekey
                if (data.size < 8) return
                val newEpoch = ByteBuffer.wrap(data, 4, 4).order(ByteOrder.LITTLE_ENDIAN).int
                handleRekey(newEpoch)
            }
            else -> Log.w(TAG, "Unknown control event variant: $variant")
        }
    }

    private fun handleRekey(newEpoch: Int) {
        val secret = sharedSecret ?: run {
            Log.w(TAG, "Rekey: no shared secret")
            return
        }
        val newD2s = hkdfSha256("openmirror-v1".toByteArray(), secret, "openmirror-v1-d2s-enc-e$newEpoch".toByteArray(), 32)
        val newS2d = hkdfSha256("openmirror-v1".toByteArray(), secret, "openmirror-v1-s2d-enc-e$newEpoch".toByteArray(), 32)
        prevControlKey = controlKey
        prevSessionKey = sessionKey
        controlKey = newD2s
        sessionKey = newS2d
        epoch = newEpoch
        Log.i(TAG, "Rotated to epoch $newEpoch")
    }

    private fun readExactFromInput(input: java.io.InputStream, buf: ByteArray, offset: Int, n: Int): Boolean {
        var pos = offset
        val end = offset + n
        while (pos < end) {
            val read = input.read(buf, pos, end - pos)
            if (read < 0) return false
            pos += read
        }
        return true
    }

    private fun performHandshake(socket: Socket): String? {
        if (Build.VERSION.SDK_INT < 28) {
            Log.w(TAG, "X25519 requires API 28+")
            return null
        }

        try {
            val input = socket.getInputStream()
            val output = socket.getOutputStream()

            // Read desktop raw public key: [4B LE len=32][32B pubkey]
            val lenBuf = readExact(input, 4)
            val peerLen = ByteBuffer.wrap(lenBuf).order(ByteOrder.LITTLE_ENDIAN).int
            if (peerLen != 32) {
                Log.e(TAG, "Unexpected pubkey len: $peerLen")
                return null
            }
            val peerRawPubKey = readExact(input, peerLen)

            // Wrap raw 32-byte key into SubjectPublicKeyInfo DER for Android JCA
            val peerX509Key = x25519RawToX509Der(peerRawPubKey)

            // Generate X25519 keypair
            val kpg = KeyPairGenerator.getInstance("X25519")
            val kp = kpg.generateKeyPair()

            // ECDH
            val ka = KeyAgreement.getInstance("X25519")
            ka.init(kp.private)
            val kf = KeyFactory.getInstance("X25519")
            val peerPub = kf.generatePublic(X509EncodedKeySpec(peerX509Key))
            ka.doPhase(peerPub, true)
            val sharedSecret = ka.generateSecret()

            // Derive session keys via HKDF-SHA256 (matches Rust derive_session_keys)
            val s2d = hkdfSha256(
                salt = "openmirror-v1".toByteArray(),
                ikm = sharedSecret,
                info = "openmirror-v1-s2d-enc".toByteArray(),
                length = 32
            )
            sessionKey = s2d

            // Derive control key (desktop-to-device)
            val d2s = hkdfSha256(
                salt = "openmirror-v1".toByteArray(),
                ikm = sharedSecret,
                info = "openmirror-v1-d2s-enc".toByteArray(),
                length = 32
            )
            controlKey = d2s
            this.sharedSecret = sharedSecret
            epoch = 0

            // Compute SAS fingerprint (order-independent: sort keys lexicographically)
            val rawPub = x509DerToRawX25519(kp.public.encoded)
            val rawPubHex = rawPub.joinToString("") { "%02x".format(it) }
            val peerPubHex = peerRawPubKey.joinToString("") { "%02x".format(it) }
            val (key1, key2) = if (rawPubHex <= peerPubHex) {
                Pair(rawPub, peerRawPubKey)
            } else {
                Pair(peerRawPubKey, rawPub)
            }
            val combined = key1 + key2
            val digest = MessageDigest.getInstance("SHA-256").digest(combined)
            val sas = digest.take(6).joinToString("") { "%02x".format(it) }

            // Send our public key back
            val respLen = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(32).array()
            output.write(respLen)
            output.write(rawPub)
            output.flush()

            Log.i(TAG, "Handshake complete (with control key), SAS: $sas")
            return sas
        } catch (e: Exception) {
            Log.e(TAG, "Handshake error: ${e.message}", e)
            return null
        }
    }

    /**
     * Convert raw 32-byte X25519 public key to SubjectPublicKeyInfo DER.
     * SEQUENCE { SEQUENCE { OID 1.3.101.110 }, BIT STRING (32 bytes) }
     */
    private fun x25519RawToX509Der(raw: ByteArray): ByteArray {
        // OID 1.3.101.110 = 06 03 2b 65 6e
        val oid = byteArrayOf(0x06, 0x03, 0x2b, 0x65, 0x6e)
        // AlgorithmIdentifier SEQUENCE { OID }
        val algId = tagLen(0x30, oid)
        // BIT STRING: tag + len + 1 byte unused bits (0x00) + raw key
        val bitStringContent = byteArrayOf(0x00) + raw
        val bitString = tagLen(0x03, bitStringContent)
        // SubjectPublicKeyInfo SEQUENCE
        return tagLen(0x30, algId + bitString)
    }

    /**
     * Convert SubjectPublicKeyInfo DER back to raw 32-byte X25519 key.
     */
    private fun x509DerToRawX25519(der: ByteArray): ByteArray {
        var pos = 0
        // Outer SEQUENCE
        pos++; pos += skipLength(der, pos)
        // Inner SEQUENCE (AlgorithmIdentifier)
        if (der[pos++] != 0x30.toByte()) throw IOException("Expected SEQUENCE")
        pos += skipLength(der, pos)
        // OID
        if (der[pos++] != 0x06.toByte()) throw IOException("Expected OID")
        val oidLen = der[pos++].toInt() and 0xFF
        pos += oidLen
        // BIT STRING
        if (der[pos++] != 0x03.toByte()) throw IOException("Expected BIT STRING")
        pos += skipLength(der, pos)
        pos++ // skip unused bits byte (0x00)
        val raw = ByteArray(32)
        System.arraycopy(der, pos, raw, 0, 32)
        return raw
    }

    private fun tagLen(tag: Int, content: ByteArray): ByteArray {
        val lenBytes = encodeLen(content.size)
        val result = ByteArray(1 + lenBytes.size + content.size)
        result[0] = tag.toByte()
        System.arraycopy(lenBytes, 0, result, 1, lenBytes.size)
        System.arraycopy(content, 0, result, 1 + lenBytes.size, content.size)
        return result
    }

    private fun encodeLen(len: Int): ByteArray = when {
        len < 0x80 -> byteArrayOf(len.toByte())
        len < 0x100 -> byteArrayOf(0x81.toByte(), len.toByte())
        else -> byteArrayOf(0x82.toByte(), (len shr 8).toByte(), len.toByte())
    }

    private fun skipLength(buf: ByteArray, pos: Int): Int {
        val b = buf[pos].toInt() and 0xFF
        return when {
            b < 0x80 -> 1
            b == 0x81 -> 2
            b == 0x82 -> 3
            else -> throw IOException("Unsupported length")
        }
    }

    private fun hkdfSha256(salt: ByteArray, ikm: ByteArray, info: ByteArray, length: Int): ByteArray {
        // Extract: PRK = HMAC-SHA256(salt, IKM)
        val extractMac = Mac.getInstance("HmacSHA256")
        extractMac.init(SecretKeySpec(salt, "HmacSHA256"))
        val prk = extractMac.doFinal(ikm)

        // Expand: OKM = HMAC-SHA256(PRK, info || counter)
        val expandMac = Mac.getInstance("HmacSHA256")
        expandMac.init(SecretKeySpec(prk, "HmacSHA256"))
        expandMac.update(info)
        expandMac.update(byteArrayOf(0x01))
        return expandMac.doFinal().copyOf(length)
    }

    private fun readExact(input: java.io.InputStream, n: Int): ByteArray {
        val buf = ByteArray(n)
        var offset = 0
        while (offset < n) {
            val read = input.read(buf, offset, n - offset)
            if (read < 0) throw IOException("EOF")
            offset += read
        }
        return buf
    }

    fun sendFrame(seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, nalData: ByteArray) {
        if (clientSocket == null) return
        if (awaitingKeyframe && !keyframe) return
        if (keyframe) awaitingKeyframe = false

        val encryptedData = encryptIfNeeded(nalData, seq) ?: return

        // Build bincode-serialized Frame (matches Rust Frame struct)
        // Frame = [frame_type: u8][seq: u64][timestamp_us: u64][stream_id: u32][payload: FramePayload]
        // Total header = 1 + 8 + 8 + 4 = 21 bytes
        val payload = buildVideoFramePayload(seq, ts, w, h, keyframe, encryptedData)
        val frameBuf = ByteBuffer.allocate(21 + payload.size).order(ByteOrder.LITTLE_ENDIAN)
        frameBuf.put(FRAME_TYPE_VIDEO)           // frame_type: u8 = 1 (variant index)
        frameBuf.putLong(seq)                     // seq: u64
        frameBuf.putLong(ts)                      // timestamp_us: u64
        frameBuf.putInt(STREAM_ID_VIDEO)          // stream_id: u32 = 1
        frameBuf.put(payload)                     // FramePayload::Video(...)

        // Wire format: [4B LE payload_len][bincode Frame]
        val bincodeData = frameBuf.array()
        val wireBuf = ByteBuffer.allocate(4 + bincodeData.size).order(ByteOrder.LITTLE_ENDIAN)
        wireBuf.putInt(bincodeData.size)
        wireBuf.put(bincodeData)

        if (!writeQueue.offer(wireBuf.array())) {
            Log.w(TAG, "sendFrame: write queue full, dropping frame seq=$seq")
        }
    }

    /**
     * Build bincode-serialized FramePayload::Video variant.
     * Layout: [1B variant_tag=1][VideoFrame struct]
     * VideoFrame: [8B seq][8B timestamp_us][1B codec=0][1B keyframe][4B width][4B height]
     *             [4B data_len][data][16B tag]
     */
    private fun buildVideoFramePayload(
        seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, encryptedData: ByteArray
    ): ByteArray {
        // encryptedData is ciphertext + 16-byte tag appended by encryptIfNeeded
        val ciphertext = encryptedData.copyOfRange(0, encryptedData.size - 16)
        val tag = encryptedData.copyOfRange(encryptedData.size - 16, encryptedData.size)

        // VideoFrame layout: seq(8) + timestamp(8) + codec(1) + keyframe(1) + width(4) + height(4) + Ciphertext
        // Ciphertext = data.len(4 bytes LE) + data + tag(16)
        val buf = ByteBuffer.allocate(1 + 8 + 8 + 1 + 1 + 4 + 4 + 4 + ciphertext.size + 16)
            .order(ByteOrder.LITTLE_ENDIAN)
        buf.put(FRAME_PAYLOAD_VIDEO_VARIANT)     // variant tag = 1 (1 byte)
        buf.putLong(seq)                          // VideoFrame.seq
        buf.putLong(ts)                           // VideoFrame.timestamp_us
        buf.put(CODEC_H264)                       // VideoFrame.codec = 0
        buf.put(if (keyframe) 1.toByte() else 0)  // VideoFrame.is_keyframe
        buf.putInt(w)                             // VideoFrame.width
        buf.putInt(h)                             // VideoFrame.height
        buf.putInt(ciphertext.size)               // Ciphertext.data len (4 bytes LE, bincode Vec)
        buf.put(ciphertext)                       // Ciphertext.data
        buf.put(tag)                              // Ciphertext.tag (16 bytes)
        return buf.array()
    }

    private fun encryptIfNeeded(nalData: ByteArray, seq: Long): ByteArray? {
        val key = sessionKey ?: return null
        if (Build.VERSION.SDK_INT < 28) return null

        return try {
            val nonce = buildNonce(epoch, seq, 1)

            val cipher = Cipher.getInstance("ChaCha20-Poly1305")
            val keySpec = SecretKeySpec(key, "ChaCha20-Poly1305")
            val ivSpec = IvParameterSpec(nonce)
            cipher.init(Cipher.ENCRYPT_MODE, keySpec, ivSpec)
            cipher.updateAAD(AAD)
            cipher.doFinal(nalData)
        } catch (e: Exception) {
            Log.e(TAG, "Encrypt failed, dropping frame: ${e.message}")
            null
        }
    }

    fun stop() {
        if (!running.compareAndSet(true, false)) return
        writeQueue.clear()
        try { clientSocket?.close() } catch (_: IOException) {}
        try { serverSocket?.close() } catch (_: IOException) {}
        clientSocket = null
        serverSocket = null
        sessionKey = null
        sharedSecret = null
        Log.i(TAG, "stop() called, frames sent=$frameCount")
        onDisconnected?.invoke()
    }

    private fun getOutputStream(): OutputStream? {
        return try {
            clientSocket?.getOutputStream()
        } catch (_: Throwable) {
            clientSocket = null
            null
        }
    }

    var onConnected: ((String) -> Unit)? = null
    var onDisconnected: (() -> Unit)? = null
    var onError: ((IOException) -> Unit)? = null

    companion object {
        private const val TAG = "OpenMirrorSocket"
        private val AAD = "openmirror-video".toByteArray()
        private val CONTROL_AAD = "openmirror-control".toByteArray()

        // Frame codec constants (match Rust bincode variant indices, 0-based)
        private const val FRAME_TYPE_VIDEO: Byte = 1   // FrameType::VideoFrame variant index
        private const val FRAME_PAYLOAD_VIDEO_VARIANT: Byte = 1  // FramePayload::Video variant index
        private const val STREAM_ID_VIDEO: Int = 1
        private const val CODEC_H264: Byte = 0
    }
}
