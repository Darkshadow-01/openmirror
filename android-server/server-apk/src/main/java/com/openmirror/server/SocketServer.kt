package com.openmirror.server

import android.os.Build
import android.util.Log
import java.io.IOException
import java.io.OutputStream
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.security.SecureRandom
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec
import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.generators.X25519KeyPairGenerator
import org.bouncycastle.crypto.params.X25519KeyGenerationParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters

/**
 * USB/LAN streaming server (port 7100).
 *
 * P1 (council security F1): control dispatch is gated on device-side desktop
 * authorization — the handshake peer's raw X25519 public key must match the
 * persisted TOFU pin ([DesktopTrust]) or control events are refused (fail
 * closed). The pin is written only after explicit on-device user confirmation
 * (SAS notification action in MirrorService). Video streaming is unaffected:
 * any peer that completes the AEAD handshake may view; only input injection
 * requires trust.
 */
/**
 * One parsed desktop→device control frame (the [4B length prefix] has already
 * been stripped by the caller). G0 wire repair: `ciphertext_len` is
 * **ciphertext-only** — Rust's `build_control_frame` writes `data.len()` and
 * appends the 16-byte tag after the ciphertext.
 */
internal data class ControlWire(
    val epoch: Int,
    val seq: Long,
    val streamId: Int,
    val ciphertext: ByteArray,
    val tag: ByteArray,
)

/**
 * Parse the wire header of an encrypted control frame:
 * [4B frame_type=0x03][4B epoch][8B seq][4B stream_id]
 * [4B ciphertext_len][ciphertext][16B tag].
 *
 * `frameType` defaults to control; G1 session-info (0x05) shares the exact
 * same envelope, so the caller passes the expected type. Unknown frame types
 * are ignored so a future frame type can't break older parsing paths.
 */
internal fun parseControlWire(frameData: ByteArray, frameType: Int = 0x03): ControlWire? {
    if (frameData.size < 24) return null
    val buf = ByteBuffer.wrap(frameData).order(ByteOrder.LITTLE_ENDIAN)
    if (buf.int != frameType) return null
    val epoch = buf.int
    val seq = buf.long
    val streamId = buf.int
    val cipherLen = buf.int
    // ct-only length: the tag must follow the ciphertext inside the frame.
    // Long arithmetic — `cipherLen + 16` as Int wraps negative near
    // Int.MAX_VALUE and would pass the check into a ~2 GiB allocation.
    if (cipherLen <= 0 || buf.remaining().toLong() < cipherLen.toLong() + 16) return null
    val ciphertext = ByteArray(cipherLen)
    buf.get(ciphertext)
    val tag = ByteArray(16)
    buf.get(tag)
    return ControlWire(epoch, seq, streamId, ciphertext, tag)
}

/**
 * G1: decode a session-info payload as a desktop display name.
 *
 * Strict UTF-8, 1..64 bytes, no control characters — a control frame relabeled
 * as session-info by an active MITM would decrypt to bincode garbage here and
 * must never surface as a "name". Returns null for anything not displayable.
 */
internal fun parseSessionInfoName(plaintext: ByteArray): String? {
    if (plaintext.isEmpty() || plaintext.size > SESSION_INFO_MAX_BYTES) return null
    val name = try {
        Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(plaintext))
            .toString()
    } catch (_: CharacterCodingException) {
        return null
    }
    if (name.isBlank() || name.any { it.isISOControl() }) return null
    return name
}

/**
 * F4①: replay decision for the ONE ordered control stream — control (0x03)
 * and session-info (0x05) consume a single epoch/seq space on a single
 * TCP stream, so frames never legitimately arrive in descending epoch
 * order (Rust `prepare_rekey` only ever increments: `new_epoch = epoch + 1`).
 * A frame from an older epoch than the window watermark is therefore always
 * a replay — including one still decryptable under `prevControlKey`, the
 * cross-epoch gap the old same-epoch-only gate missed (a captured old-epoch
 * frame could re-dispatch control events, worst case a replayed Rekey that
 * regresses the device keyset). Same-epoch seq must strictly increase. The
 * watermark itself advances only after AEAD success (see decryptGated), so a
 * forged frame can't freeze legitimate control (G0).
 *
 * Pure JVM (no android.util.Log) so plain JUnit can assert the gate — same
 * precedent as [DesktopTrust].
 */
internal fun isControlReplay(
    epoch: Int,
    seq: Long,
    windowEpoch: Int,
    windowSeq: Long,
): Boolean = epoch < windowEpoch || (epoch == windowEpoch && seq <= windowSeq)

/**
 * AEAD nonce for one frame — byte-identical to Rust
 * `Nonce::from_seq_and_stream` (epoch 0: [8B seq BE][4B stream BE]) and
 * `Nonce::from_epoch_seq_stream` (epoch > 0: [4B epoch BE][4B stream BE]
 * [4B seq BE]). G0 wire repair: the old epoch-form nonce at epoch 0 never
 * matched what the desktop encrypts with.
 */
internal fun buildWireNonce(epoch: Int, seq: Long, streamId: Int): ByteArray {
    val nonce = ByteArray(12)
    if (epoch == 0) {
        for (i in 0 until 8) {
            nonce[i] = (seq shr (56 - 8 * i)).toByte()
        }
        for (i in 0 until 4) {
            nonce[8 + i] = (streamId shr (24 - 8 * i)).toByte()
        }
    } else {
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
    }
    return nonce
}

internal class SocketServer(
    private val port: Int = 7100,
    private val trust: DesktopTrust? = null,
    audioAvailable: Boolean = false,
    private val videoCapabilities: VideoCapabilities = VideoCapabilities(emptyList()),
    private val deviceFingerprint: String? = null,
    private val controlSupported: Boolean = true,
) {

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
    // Ticket #87: USB audio parity — capability honesty and ABR tracking.
    @Volatile private var audioAvailable: Boolean = audioAvailable
    @Volatile private var capabilitySeq: Long = 0
    internal val abr = AbrRateController()
    // P1: device-side authorization state for the current connection.
    @Volatile private var currentPeerPubKey: ByteArray? = null
    @Volatile private var controlAuthorized: Boolean = false
    // G1: display name received before trust was confirmed — surfaced through
    // onSessionInfo only once the user pins the desktop (post-TOFU).
    @Volatile private var pendingSessionName: String? = null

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
                var sessionConnected = false
                try {
                    Log.i(TAG, "Waiting for accept...")
                    val socket = serverSocket!!.accept()
                    clientSocket = socket
                    awaitingKeyframe = true
                    sessionKey = null
                    controlKey = null
                    sharedSecret = null
                    epoch = 0
                    resetReplayWindow()
                    capabilitySeq = 0
                    abr.reset()
                    currentPeerPubKey = null
                    controlAuthorized = false
                    pendingSessionName = null
                    Log.i(TAG, "Client connected: ${socket.remoteSocketAddress}")

                    val sas = performHandshake(socket)
                    if (sas == null) {
                        Log.e(TAG, "Handshake failed, closing")
                        socket.close()
                        clientSocket = null
                        currentPeerPubKey = null
                        controlAuthorized = false
                        InjectorBridge.resetInputMode()
                        continue
                    }

                    // P1: authorize control dispatch against the TOFU pin. Fail closed —
                    // an untrusted peer may stream video but never inject input.
                    val peer = currentPeerPubKey
                    val authorized = trust != null && trust.isTrusted(peer)
                    controlAuthorized = authorized
                    if (authorized) {
                        Log.i(TAG, "Desktop trusted (TOFU pin match); control dispatch enabled")
                    } else {
                        Log.w(TAG, "Desktop not trusted — control dispatch DISABLED until on-device confirmation")
                    }

                    // Ticket #87: advertise honest audio availability before the
                    // first video frame so the desktop can disable audio instead
                    // of showing a silent stream.
                    sendCapabilities()
                    // Ticket #101: probed video support + stable discovery
                    // fingerprint so desktop per-device prefs apply over USB.
                    sendVideoCapabilities()
                    sendDeviceIdentity()
                    onConnected?.invoke(sas, authorized)
                    sessionConnected = true
                    handleClientInput(socket)
                    sessionConnected = false
                    // Trusted session ended: destroy any UHID device/restore injection.
                    InjectorBridge.resetInputMode()
                    Log.i(TAG, "Client handler exiting")
                } catch (e: IOException) {
                    Log.e(TAG, "Socket error: ${e.message}")
                    // Trusted session ended abruptly: restore injected input.
                    InjectorBridge.resetInputMode()
                    if (sessionConnected && running.get()) {
                        sessionConnected = false
                        onDisconnected?.invoke()
                    }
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
     * Frame data: [4B LE frame_type][4B LE epoch][8B LE seq][4B LE stream_id]...
     * For control (frame_type=0x03) and session-info (0x05):
     * [...][4B LE ciphertext_len][ciphertext][16B tag]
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
                currentPeerPubKey = null
                controlAuthorized = false
                InjectorBridge.resetInputMode()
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
                currentPeerPubKey = null
                controlAuthorized = false
                InjectorBridge.resetInputMode()
                onDisconnected?.invoke()
                return
            }

            // Parse frame header: [4B frame_type][4B epoch][8B seq][4B stream_id][...]
            if (frameData.size < 16) continue
            val frameType = ByteBuffer.wrap(frameData, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int

            when (frameType) {
                0x03 -> handleControlFrame(frameData)
                FRAME_TYPE_SESSION_INFO -> handleSessionInfoFrame(frameData)
                FRAME_TYPE_ABR_FEEDBACK -> handleAbrFeedbackFrame(frameData)
                FRAME_TYPE_VIDEO_SETTINGS -> handleVideoSettingsFrame(frameData)
                // else: unknown frame type, ignore (old peers never send 0x05)
            }
        }
    }

    /**
     * Replay-check + decrypt an envelope on the control stream.
     *
     * Shared by control (0x03) and session-info (0x05): both consume the same
     * epoch/seq space, so both pass the same window. The window rejects any
     * frame below its epoch watermark (F4① — descending epoch = replay on a
     * single ordered stream) and advances only after AEAD verification, so a
     * forged frame with a huge seq can't freeze legitimate control (G0).
     */
    private fun decryptGated(wire: ControlWire, what: String): ByteArray? {
        if (isControlReplay(wire.epoch, wire.seq, lastControlEpoch, lastControlSeq)) {
            Log.w(TAG, "Replay detected on $what: epoch=${wire.epoch} seq=${wire.seq} vs window epoch=$lastControlEpoch seq=$lastControlSeq")
            return null
        }
        val plaintext = decryptWithEpoch(wire.epoch, wire.seq, wire.streamId, wire.ciphertext, wire.tag)
            ?: return null
        // Only a frame that authenticated advances the replay window.
        lastControlEpoch = wire.epoch
        lastControlSeq = wire.seq
        // F4①: prev-epoch keys expire on the first authenticated CURRENT-epoch
        // frame. From that point the epoch gate above rejects every lower-epoch
        // frame before AEAD, so keeping prevControlKey/prevSessionKey any longer
        // would only widen the replay surface of a captured old-epoch frame.
        if (wire.epoch == epoch) {
            prevControlKey = null
            prevSessionKey = null
        }
        return plaintext
    }

    /**
     * F4④: the replay window is keyed to the handshake keypair, not the
     * process — every new handshake restarts epoch numbering at 0 with a
     * fresh shared secret, so a watermark left by session A must never
     * (a) reject session B's epoch-0 frames or (b) interact with replays
     * across sessions. Reset wherever a new handshake installs keys (and
     * defensively on accept, before the handshake runs).
     */
    private fun resetReplayWindow() {
        prevSessionKey = null
        prevControlKey = null
        lastControlSeq = -1
        lastControlEpoch = -1
    }

    /**
     * Parse and handle an encrypted control event frame.
     * Wire format: [4B frame_type][4B epoch][8B seq][4B stream_id][4B ciphertext_len][ciphertext][16B tag]
     */
    private fun handleControlFrame(frameData: ByteArray) {
        try {
            // G0: shared parser — ct-only ciphertext_len, epoch + seq header
            // layout matching Rust build_control_frame.
            val wire = parseControlWire(frameData) ?: run {
                Log.w(TAG, "Malformed or unknown control frame dropped")
                return
            }
            decryptGated(wire, "control")?.let { dispatchControlEvent(it) }
        } catch (e: Exception) {
            Log.e(TAG, "Control frame decrypt/parse failed: ${e.message}")
        }
    }

    /**
     * G1: desktop display name — frame_type 0x05, same envelope/key/seq space
     * as control. The name reaches onSessionInfo only after TOFU trust: an
     * untrusted desktop may stream video but must not label itself on the
     * device screen until the user confirms the SAS pin.
     */
    private fun handleSessionInfoFrame(frameData: ByteArray) {
        try {
            val wire = parseControlWire(frameData, FRAME_TYPE_SESSION_INFO) ?: run {
                Log.w(TAG, "Malformed session-info frame dropped")
                return
            }
            val plaintext = decryptGated(wire, "session-info") ?: return
            val name = parseSessionInfoName(plaintext) ?: run {
                // Decrypts, but isn't displayable (e.g. a control frame an
                // active MITM relabeled 0x03 → 0x05) — never surface it.
                Log.w(TAG, "Session-info payload is not a displayable name; dropped")
                return
            }
            if (controlAuthorized) {
                onSessionInfo?.invoke(name)
            } else {
                pendingSessionName = name
                Log.i(TAG, "Session-info deferred until desktop is trusted")
            }
        } catch (e: Exception) {
            Log.e(TAG, "Session-info decrypt/parse failed: ${e.message}")
        }
    }

    /**
     * Ticket #87: USB audio-derived ABR feedback (frame_type 0x0F), same
     * control envelope/seq space as control. Untrusted peers never move the
     * rate; malformed or out-of-range feedback fails closed.
     *
     * shortcut: accepted target is tracked without an actuator (shared USB
     * H264Encoder has no bitrate setter, same limit as LAN); add a USB-only
     * encoder adapter when one exists.
     */
    private fun handleAbrFeedbackFrame(frameData: ByteArray) {
        try {
            val wire = parseControlWire(frameData, FRAME_TYPE_ABR_FEEDBACK) ?: run {
                Log.w(TAG, "Malformed ABR feedback frame dropped")
                return
            }
            if (!controlAuthorized) {
                Log.w(TAG, "ABR feedback refused: desktop not authorized")
                return
            }
            val plaintext = decryptGated(wire, "abr-feedback") ?: return
            val feedback = decodeAbrFeedback(plaintext) ?: run {
                Log.w(TAG, "Malformed ABR feedback payload dropped")
                return
            }
            if (abr.applyFeedback(feedback)) {
                Log.d(TAG, "ABR target updated: ${abr.targetKbps} kbps")
            }
        } catch (e: Exception) {
            Log.e(TAG, "ABR feedback decrypt/parse failed: ${e.message}")
        }
    }

    /**
     * Ticket #101: USB live video quality settings (frame_type 0x14), same
     * control envelope/seq space as control. Only a TOFU-authorized desktop
     * may retune the encoder; malformed or unsupported settings fail closed.
     */
    private fun handleVideoSettingsFrame(frameData: ByteArray) {
        try {
            val wire = parseControlWire(frameData, FRAME_TYPE_VIDEO_SETTINGS) ?: run {
                Log.w(TAG, "Malformed video settings frame dropped")
                return
            }
            if (!controlAuthorized) {
                Log.w(TAG, "Video settings refused: desktop not authorized")
                return
            }
            val plaintext = decryptGated(wire, "video-settings") ?: return
            val settings = decodeVideoSettings(plaintext) ?: run {
                Log.w(TAG, "Malformed video settings payload dropped")
                return
            }
            if (!videoCapabilitiesSupportSettings(videoCapabilities, settings)) {
                Log.w(TAG, "Video settings unsupported by advertised encoder capabilities; dropped")
                return
            }
            if (onVideoSettings?.invoke(settings) != true) {
                Log.w(TAG, "Video settings rejected by encoder")
            }
        } catch (e: Exception) {
            Log.e(TAG, "Video settings decrypt/parse failed: ${e.message}")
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
            val nonce = buildWireNonce(ep, seq, streamId)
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

    /**
     * Dispatch a deserialized control event to the input injector.
     * Bincode format: [4B variant tag] + variant data
     * 0=Touch, 1=Key, 2=Scroll, 3=Rotate, 4=Rekey, 5=Clipboard, 6=Text,
     * 7=MultiTouch, 8=DeviceControl, 9=InputMode, 10=RelativeMouse (Rust
     * ControlEvent order; 0..=4 bytes frozen, later variants appended).
     */
    /** True only for a trusted desktop whose persisted switch allows [capability]. */
    internal fun inboundAllows(capability: Int): Boolean =
        controlAuthorized &&
            (capability != CAPABILITY_CONTROL || controlSupported) &&
            trust?.allows(currentPeerPubKey, capability) == true

    private fun dispatchControlEvent(data: ByteArray) {
        // P1 gate: refuse ALL control events (incl. rekey) from an unauthorized
        // peer. Requires a matching TOFU pin plus on-device confirmation.
        if (!controlAuthorized) {
            Log.w(TAG, "Control event refused: desktop not authorized (TOFU pin missing or mismatch)")
            return
        }
        if (data.size < 4) return
        val variant = ByteBuffer.wrap(data, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int

        when (variant) {
            0, 1, 2, 3, 6, 7, 8, 9, 10 -> { // Touch / Key / Scroll / Rotate / Text / MultiTouch / DeviceControl / InputMode / RelativeMouse — validated then forwarded to the shell-UID injector
                if (!inboundAllows(CAPABILITY_CONTROL)) {
                    if (variant == 3) {
                        Log.w(TAG, "Rotate refused: control disabled for this desktop")
                    } else {
                        Log.w(TAG, "Control event refused: control disabled for this desktop")
                    }
                    return
                }
                val command = parseInjectionCommand(data) ?: run {
                    Log.w(TAG, "Malformed control event dropped: variant=$variant size=${data.size}")
                    return
                }
                if (!InjectorBridge.send(command)) {
                    Log.w(TAG, "Control event not delivered: injector unavailable or send failed (variant=$variant)")
                }
            }
            4 -> { // Rekey
                if (!inboundAllows(CAPABILITY_CONTROL)) {
                    Log.w(TAG, "Rekey refused: control disabled for this desktop")
                    return
                }
                if (data.size < 8) return
                val newEpoch = ByteBuffer.wrap(data, 4, 4).order(ByteOrder.LITTLE_ENDIAN).int
                handleRekey(newEpoch)
            }
            5 -> { // Clipboard — fail-closed parse; content is never logged
                if (!inboundAllows(CAPABILITY_CLIPBOARD)) {
                    Log.w(TAG, "Clipboard event refused: clipboard disabled for this desktop")
                    return
                }
                val text = parseClipboardEvent(data) ?: run {
                    Log.w(TAG, "Malformed clipboard event dropped")
                    return
                }
                onClipboard?.invoke(text)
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
            // P1: retain the peer identity for TOFU authorization after handshake.
            currentPeerPubKey = peerRawPubKey

            // X25519 via BouncyCastle lightweight API -- Android's JCA has no
            // X25519 on-device (NoSuchAlgorithmException), per docs/TRD "Crypto:
            // BouncyCastle".
            val generator = X25519KeyPairGenerator()
            generator.init(X25519KeyGenerationParameters(SecureRandom()))
            val kp = generator.generateKeyPair()
            val ourPub = kp.public as X25519PublicKeyParameters

            val agreement = X25519Agreement()
            agreement.init(kp.private)
            val sharedSecret = ByteArray(32)
            agreement.calculateAgreement(X25519PublicKeyParameters(peerRawPubKey, 0), sharedSecret, 0)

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
            // F4④: keys just installed → watermark belongs to this keypair only.
            resetReplayWindow()

            // Compute SAS fingerprint (order-independent: sort keys lexicographically)
            val rawPub = ourPub.encoded
            val sas = computeSasWords(rawPub, peerRawPubKey)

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

    private fun localAllows(capability: Int): Boolean {
        if (capability == CAPABILITY_CONTROL && !controlSupported) return false
        // Untrusted USB peers get the safe defaults (screen + control) until
        // the desktop pin is confirmed; tests without a trust store allow all.
        val mask = when {
            trust == null -> KNOWN_CAPABILITIES
            controlAuthorized -> trust.permissions()
            else -> DesktopTrust.DEFAULT_PERMISSIONS
        }
        return mask and capability != 0
    }

    fun sendFrame(
        seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, nalData: ByteArray,
        codec: Int = VIDEO_CODEC_H264,
    ) {
        if (clientSocket == null) return
        if (!localAllows(CAPABILITY_VIDEO)) return
        if (!validVideoCodec(codec)) return
        if (awaitingKeyframe && !keyframe) return
        if (keyframe) awaitingKeyframe = false

        val encryptedData = encryptIfNeeded(nalData, seq) ?: return
        val wire = buildVideoWireFrame(seq, ts, w, h, keyframe, encryptedData, codec)

        if (!writeQueue.offer(wire)) {
            Log.w(TAG, "sendFrame: write queue full, dropping frame seq=$seq")
        }
    }

    /**
     * Ticket #87: one Opus frame on the encrypted USB stream, sealed with the
     * same s2d key as video but on its own stream id/AAD/nonce space.
     */
    internal fun sendAudio(frame: AudioFrame): Boolean {
        if (clientSocket == null) return false
        if (!localAllows(CAPABILITY_AUDIO)) return false
        val payload = encodeAudioFrame(frame) ?: return false
        val encrypted = encryptSealedPayload(payload, frame.seq, STREAM_ID_AUDIO, AUDIO_AAD)
            ?: return false
        val wire = buildAudioWireFrame(frame.seq, frame.timestampUs, encrypted)
        if (!writeQueue.offer(wire)) {
            Log.w(TAG, "sendAudio: write queue full, dropping audio seq=${frame.seq}")
            return false
        }
        return true
    }

    /** Honest audio-availability report; a later update disables desktop audio. */
    fun reportAudioUnavailable() {
        if (!audioAvailable) return
        audioAvailable = false
        if (clientSocket != null && sessionKey != null) sendCapabilities()
    }

    /**
     * Ticket #87: send the device's capability advertisement (including the
     * honest CAPABILITY_AUDIO bit) on the handshake stream. Called after each
     * handshake and again if audio capture turns out to be unavailable.
     */
    @Synchronized
    private fun sendCapabilities() {
        val permissions = when {
            trust == null -> KNOWN_CAPABILITIES
            controlAuthorized -> trust.permissions()
            else -> DesktopTrust.DEFAULT_PERMISSIONS
        }
        val mask = (androidCapabilities(
            Build.VERSION.SDK_INT,
            controlSupported = controlSupported,
        ) and permissions).let {
            if (audioAvailable) it else it and CAPABILITY_AUDIO.inv()
        }
        val caps = CapabilityNegotiation(PROTOCOL_VERSION, mask, "Android")
        val payload = encodeCapabilityNegotiation(caps) ?: return
        val seq = capabilitySeq
        val encrypted = encryptSealedPayload(payload, seq, STREAM_ID_HANDSHAKE, CAPABILITIES_AAD)
            ?: return
        capabilitySeq = seq + 1
        val wire = buildCapabilityWireFrame(seq, encrypted)
        if (!writeQueue.offer(wire)) {
            Log.w(TAG, "sendCapabilities: write queue full, capability report dropped")
        }
    }

    /**
     * Ticket #101: advertise the probed video encoder support on stream 0
     * (sealed with the capability AAD). Empty capabilities are not sent.
     */
    @Synchronized
    private fun sendVideoCapabilities() {
        if (videoCapabilities.codecs.isEmpty()) return
        val payload = encodeVideoCapabilities(videoCapabilities) ?: return
        val seq = capabilitySeq
        val encrypted = encryptSealedPayload(payload, seq, STREAM_ID_HANDSHAKE, CAPABILITIES_AAD)
            ?: return
        capabilitySeq = seq + 1
        val wire = buildSealedPayloadWireFrame(
            FRAME_TYPE_BINCODE_VIDEO_CAPABILITIES,
            FRAME_PAYLOAD_VIDEO_CAPABILITIES_VARIANT,
            seq,
            0,
            STREAM_ID_HANDSHAKE,
            encrypted,
        )
        if (!writeQueue.offer(wire)) {
            Log.w(TAG, "sendVideoCapabilities: write queue full, report dropped")
        }
    }

    /** Ticket #101: seal the device's 16-hex discovery fingerprint for USB. */
    @Synchronized
    private fun sendDeviceIdentity() {
        val fingerprint = deviceFingerprint ?: return
        if (fingerprint.length != 16 || !fingerprint.all { it in '0'..'9' || it in 'a'..'f' }) return
        val seq = capabilitySeq
        val encrypted = encryptSealedPayload(
            fingerprint.toByteArray(Charsets.UTF_8),
            seq,
            STREAM_ID_HANDSHAKE,
            CAPABILITIES_AAD,
        ) ?: return
        capabilitySeq = seq + 1
        val wire = buildSealedPayloadWireFrame(
            FRAME_TYPE_BINCODE_DEVICE_IDENTITY,
            FRAME_PAYLOAD_DEVICE_IDENTITY_VARIANT,
            seq,
            0,
            STREAM_ID_HANDSHAKE,
            encrypted,
        )
        if (!writeQueue.offer(wire)) {
            Log.w(TAG, "sendDeviceIdentity: write queue full, identity dropped")
        }
    }

    /** bincode USB audio frame: FrameType::AudioFrame index 3, payload Audio index 2. */
    internal fun buildAudioWireFrame(
        seq: Long, ts: Long, encryptedData: ByteArray
    ): ByteArray = buildSealedPayloadWireFrame(
        FRAME_TYPE_BINCODE_AUDIO, FRAME_PAYLOAD_AUDIO_VARIANT, seq, ts, STREAM_ID_AUDIO, encryptedData
    )

    /** bincode capability report: FrameType index 10, payload Capabilities index 3. */
    internal fun buildCapabilityWireFrame(seq: Long, encryptedData: ByteArray): ByteArray =
        buildSealedPayloadWireFrame(
            FRAME_TYPE_BINCODE_CAPABILITIES, FRAME_PAYLOAD_CAPABILITIES_VARIANT,
            seq, 0, STREAM_ID_HANDSHAKE, encryptedData
        )

    /**
     * bincode `Frame` + 4B LE length prefix for the sealed single-ciphertext
     * payloads (Audio/Capabilities). Layout matches Rust
     * `FramePayload::{Audio,Capabilities}(Ciphertext)`.
     */
    private fun buildSealedPayloadWireFrame(
        frameType: Int,
        payloadVariant: Int,
        seq: Long,
        ts: Long,
        streamId: Int,
        encryptedData: ByteArray,
    ): ByteArray {
        val ciphertext = encryptedData.copyOfRange(0, encryptedData.size - 16)
        val tag = encryptedData.copyOfRange(encryptedData.size - 16, encryptedData.size)

        val payload = ByteBuffer.allocate(4 + 8 + ciphertext.size + 16).order(ByteOrder.LITTLE_ENDIAN)
        payload.putInt(payloadVariant)
        payload.putLong(ciphertext.size.toLong())
        payload.put(ciphertext)
        payload.put(tag)

        val frameBuf = ByteBuffer.allocate(24 + payload.capacity()).order(ByteOrder.LITTLE_ENDIAN)
        frameBuf.putInt(frameType)
        frameBuf.putLong(seq)
        frameBuf.putLong(ts)
        frameBuf.putInt(streamId)
        frameBuf.put(payload.array())

        val bincodeData = frameBuf.array()
        val wireBuf = ByteBuffer.allocate(4 + bincodeData.size).order(ByteOrder.LITTLE_ENDIAN)
        wireBuf.putInt(bincodeData.size)
        wireBuf.put(bincodeData)
        return wireBuf.array()
    }

    /**
     * Build the complete wire frame for one video frame — G0 wire repair,
     * byte-identical to Rust `bincode::serialize(Frame)` + 4B LE length prefix:
     *
     * [4B LE len][frame_type u32 = FrameType::VideoFrame serde index 0]
     * [seq u64][timestamp_us u64][stream_id u32]
     * [FramePayload::Video: u32 variant 0][VideoFrame fields][Ciphertext]
     *
     * Internal (not private) so WireVectorTest can assert these bytes against
     * the Rust-generated vector in crypto-vectors.json.
     */
    internal fun buildVideoWireFrame(
        seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, encryptedData: ByteArray,
        codec: Int = VIDEO_CODEC_H264,
    ): ByteArray {
        require(validVideoCodec(codec)) { "unsupported video codec" }
        val payload = buildVideoFramePayload(seq, ts, w, h, keyframe, encryptedData, codec)

        // bincode Frame header: frame_type u32, seq u64, timestamp_us u64, stream_id u32
        val frameBuf = ByteBuffer.allocate(24 + payload.size).order(ByteOrder.LITTLE_ENDIAN)
        frameBuf.putInt(FRAME_TYPE_VIDEO)         // frame_type: u32 = serde variant index 0
        frameBuf.putLong(seq)                     // seq: u64
        frameBuf.putLong(ts)                      // timestamp_us: u64
        frameBuf.putInt(STREAM_ID_VIDEO)          // stream_id: u32 = 1
        frameBuf.put(payload)                     // FramePayload::Video(...)

        // Wire format: [4B LE payload_len][bincode Frame]
        val bincodeData = frameBuf.array()
        val wireBuf = ByteBuffer.allocate(4 + bincodeData.size).order(ByteOrder.LITTLE_ENDIAN)
        wireBuf.putInt(bincodeData.size)
        wireBuf.put(bincodeData)
        return wireBuf.array()
    }

    /**
     * Build bincode-serialized FramePayload::Video variant — G0 wire repair:
     * bincode serde emits the enum discriminant as a **u32 declaration index**
     * (FramePayload::Video is declared first → 0) and Vec<u8> lengths as u64.
     *
     * Layout: [4B variant_tag=0][VideoFrame struct]
     * VideoFrame: [8B seq][8B timestamp_us][1B codec][1B keyframe][4B width][4B height]
     *             [8B data_len][data][16B tag]
     */
    private fun buildVideoFramePayload(
        seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, encryptedData: ByteArray,
        codec: Int,
    ): ByteArray {
        // encryptedData is ciphertext + 16-byte tag appended by encryptIfNeeded
        val ciphertext = encryptedData.copyOfRange(0, encryptedData.size - 16)
        val tag = encryptedData.copyOfRange(encryptedData.size - 16, encryptedData.size)

        val buf = ByteBuffer.allocate(4 + 8 + 8 + 1 + 1 + 4 + 4 + 8 + ciphertext.size + 16)
            .order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(FRAME_PAYLOAD_VIDEO_VARIANT)   // bincode u32 variant (Video = 0)
        buf.putLong(seq)                          // VideoFrame.seq
        buf.putLong(ts)                           // VideoFrame.timestamp_us
        buf.put(codec.toByte())                   // VideoFrame.codec
        buf.put(if (keyframe) 1.toByte() else 0)  // VideoFrame.is_keyframe
        buf.putInt(w)                             // VideoFrame.width
        buf.putInt(h)                             // VideoFrame.height
        buf.putLong(ciphertext.size.toLong())     // Ciphertext.data len (bincode Vec<u8> = u64)
        buf.put(ciphertext)                       // Ciphertext.data
        buf.put(tag)                              // Ciphertext.tag (16 bytes)
        return buf.array()
    }

    private fun encryptIfNeeded(nalData: ByteArray, seq: Long): ByteArray? =
        encryptSealedPayload(nalData, seq, STREAM_ID_VIDEO, AAD)

    /**
     * Seal one device→desktop payload under the current s2d key and epoch.
     * Video, audio and capability reports differ only in stream id + AAD.
     */
    private fun encryptSealedPayload(
        plaintext: ByteArray,
        seq: Long,
        streamId: Int,
        aad: ByteArray,
    ): ByteArray? {
        val key = sessionKey ?: return null
        if (Build.VERSION.SDK_INT < 28) return null

        return try {
            val nonce = buildWireNonce(epoch, seq, streamId)

            val cipher = Cipher.getInstance("ChaCha20-Poly1305")
            val keySpec = SecretKeySpec(key, "ChaCha20-Poly1305")
            val ivSpec = IvParameterSpec(nonce)
            cipher.init(Cipher.ENCRYPT_MODE, keySpec, ivSpec)
            cipher.updateAAD(aad)
            cipher.doFinal(plaintext)
        } catch (e: Exception) {
            Log.e(TAG, "Encrypt failed, dropping payload: ${e.message}")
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
        currentPeerPubKey = null
        controlAuthorized = false
        InjectorBridge.resetInputMode()
        pendingSessionName = null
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

    /**
     * P1: pin the current handshake peer as trusted and enable control dispatch.
     * Called only after the user explicitly confirms the SAS on-device
     * (MirrorService notification action). Fail closed when no peer is connected
     * or no trust store was provided.
     */
    fun trustCurrentDesktop(): Boolean {
        val peer = currentPeerPubKey
        if (peer == null || trust == null) {
            Log.w(TAG, "trustCurrentDesktop: no connected peer or no trust store")
            return false
        }
        trust.trust(peer)
        controlAuthorized = true
        Log.i(TAG, "Desktop pinned after explicit confirmation; control dispatch enabled")
        // #101: resend video capabilities/identity now that settings are
        // accepted, so prefs sent before trust can be applied live.
        sendVideoCapabilities()
        sendDeviceIdentity()
        // G1: surface a display name that arrived before trust was confirmed.
        pendingSessionName?.let { name ->
            pendingSessionName = null
            onSessionInfo?.invoke(name)
        }
        return true
    }

    var onConnected: ((String, Boolean) -> Unit)? = null  // (sas, trusted)
    var onDisconnected: (() -> Unit)? = null
    var onError: ((IOException) -> Unit)? = null
    // G1: desktop display name, fired only post-TOFU-trust.
    var onSessionInfo: ((String) -> Unit)? = null
    // Phase 2a: post-trust clipboard text (volatile; callers must not persist).
    var onClipboard: ((String) -> Unit)? = null
    // Ticket #101: live USB video settings apply; false = encoder refused.
    var onVideoSettings: ((VideoSettings) -> Boolean)? = null

    companion object {
        private const val TAG = "OpenMirrorSocket"
        private val AAD = "openmirror-video".toByteArray()
        private val CONTROL_AAD = "openmirror-control".toByteArray()
        // Ticket #87: USB audio/capability sealed payload AADs (Rust AUDIO_AAD /
        // CAPABILITIES_AAD) and stream ids.
        private val AUDIO_AAD = "openmirror-audio".toByteArray()
        private val CAPABILITIES_AAD = "openmirror-caps".toByteArray()
        private const val STREAM_ID_HANDSHAKE: Int = 0
        private const val STREAM_ID_AUDIO: Int = 2

        // G1: envelope frame type carrying the desktop display name; Rust's
        // SESSION_INFO_FRAME_TYPE. Peers that predate it ignore unknown types.
        private const val FRAME_TYPE_SESSION_INFO: Int = 0x05

        // Frame codec constants — G0 wire repair: bincode serializes enum
        // discriminants as u32 *declaration indices* (0-based), and
        // FrameType::VideoFrame / FramePayload::Video are both declared first.
        private const val FRAME_TYPE_VIDEO: Int = 0
        private const val FRAME_PAYLOAD_VIDEO_VARIANT: Int = 0
        private const val STREAM_ID_VIDEO: Int = 1
        // Ticket #87 bincode declaration indices: FrameType::AudioFrame = 3,
        // FrameType::CapabilityNegotiation = 10; FramePayload::Audio = 2,
        // FramePayload::Capabilities = 3.
        private const val FRAME_TYPE_BINCODE_AUDIO: Int = 3
        private const val FRAME_TYPE_BINCODE_CAPABILITIES: Int = 10
        private const val FRAME_TYPE_BINCODE_VIDEO_CAPABILITIES: Int = 13
        private const val FRAME_TYPE_BINCODE_DEVICE_IDENTITY: Int = 14
        private const val FRAME_PAYLOAD_AUDIO_VARIANT: Int = 2
        private const val FRAME_PAYLOAD_CAPABILITIES_VARIANT: Int = 3
        private const val FRAME_PAYLOAD_VIDEO_CAPABILITIES_VARIANT: Int = 4
        private const val FRAME_PAYLOAD_DEVICE_IDENTITY_VARIANT: Int = 5
    }
}
