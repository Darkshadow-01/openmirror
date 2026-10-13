package com.openmirror.server

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.PersistableBundle
import android.util.Log
import java.io.IOException
import java.io.OutputStream
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Cipher
import javax.crypto.Mac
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
    if (plaintext.isEmpty() || plaintext.size > 64) return null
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
 * C3 (Direction B): max UTF-8 **bytes** of a desktop→device clipboard seed —
 * mirrored from Rust `protocol::control::CLIPBOARD_TEXT_MAX_BYTES` (pinned by
 * crates/core/tests/android_wire_contract.rs). 256 KiB is far beyond any real
 * clipboard payload and keeps `ClipData`'s ~1 MiB binder transaction with
 * headroom, so a hostile length can neither OOM this process nor trip
 * TransactionTooLargeException.
 */
internal const val CLIPBOARD_TEXT_MAX_BYTES: Int = 262144

/**
 * C3: decode a decrypted `ControlEvent::Clipboard` payload — bincode 1.x
 * `[4B LE variant=5][8B LE UTF-8 byte length][bytes]`.
 *
 * Fail-closed validation, pure JVM so plain JUnit can assert it: variant must
 * be 5, the length field must be 1..CLIPBOARD_TEXT_MAX_BYTES AND bounded by
 * the bytes that actually arrived (a forged u64 never reaches an allocation),
 * and the text must be strict UTF-8. Returns null for anything malformed —
 * the caller drops the event BEFORE any binder call. Content is verbatim
 * clipboard data (newlines, tabs, NULs survive), and THE TEXT IS NEVER LOGGED
 * — clipboard is password/2FA-class data (AGENTS.md security rule).
 */
internal fun parseClipboardText(data: ByteArray): String? {
    if (data.size < 12) return null
    val buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
    if (buf.int != 5) return null // ControlEvent::Clipboard = variant 5
    val len = buf.long
    if (len <= 0 || len > CLIPBOARD_TEXT_MAX_BYTES) return null
    if (buf.remaining().toLong() < len) return null // forged length → fail closed
    val bytes = ByteArray(len.toInt())
    buf.get(bytes)
    return try {
        Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(bytes))
            .toString()
    } catch (_: CharacterCodingException) {
        null
    }
}

/** Tag for the clipboard setter — fixed strings only, never payload bytes. */
private const val CLIP_TAG = "OpenMirrorClipboard"

/**
 * C3: push a validated clipboard seed into the system clipboard, marked
 * sensitive (`EXTRA_IS_SENSITIVE`) so Android 13+ never previews it.
 *
 * Setting the clipboard needs NO permission and NO window focus (AOSP gates
 * clipboard *reads* behind focus since Android 10, not writes) — zero new
 * manifest permissions. `ClipDescription.extras` exists from API 24 (server
 * minSdk 23, hence the guard — below it there is no sensitivity mechanism
 * either); from API 33 the platform constant is used, below that its literal
 * value `android.content.extra.IS_SENSITIVE`.
 *
 * NEVER logs the text — only fixed messages and exception class names.
 */
internal fun setClipboardText(context: Context?, text: String) {
    if (context == null) {
        Log.w(CLIP_TAG, "Clipboard seed dropped: no context")
        return
    }
    try {
        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        if (manager == null) {
            Log.w(CLIP_TAG, "Clipboard seed dropped: no ClipboardManager")
            return
        }
        val clip = ClipData.newPlainText("OpenMirror", text)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            val sensitiveKey =
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    ClipDescription.EXTRA_IS_SENSITIVE
                } else {
                    "android.content.extra.IS_SENSITIVE"
                }
            clip.description.extras = PersistableBundle().apply {
                putBoolean(sensitiveKey, true)
            }
        }
        manager.setPrimaryClip(clip)
    } catch (e: Exception) {
        // Exception CLASS only — a message could echo payload bytes.
        Log.w(CLIP_TAG, "setPrimaryClip failed: ${e.javaClass.simpleName}")
    }
}

/**
 * F4①: replay decision for the ONE ordered control stream — control (0x03)
 * and session-info (0x05) consume a single epoch/seq space on a single
 * QUIC/TCP stream, so frames never legitimately arrive in descending epoch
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

class SocketServer(
    private val port: Int = 7100,
    private val trust: DesktopTrust? = null,
    // C3: clipboard writes need a Context (CLIPBOARD_SERVICE); MirrorService
    // passes its service context, tests use the default null (write no-ops).
    private val context: Context? = null,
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

                    onConnected?.invoke(sas, authorized)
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
                onDisconnected?.invoke()
                return
            }

            // Parse frame header: [4B frame_type][4B epoch][8B seq][4B stream_id][...]
            if (frameData.size < 16) continue
            val frameType = ByteBuffer.wrap(frameData, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int

            when (frameType) {
                0x03 -> handleControlFrame(frameData)
                FRAME_TYPE_SESSION_INFO -> handleSessionInfoFrame(frameData)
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
     * 0=Touch, 1=Key, 2=Scroll, 3=Rotate, 4=Rekey, 5=Clipboard (Rust
     * ControlEvent order — 0..=4 frozen, C3 appended Clipboard = 5)
     */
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
            3 -> { // Rotate — Rust sends Rotate at variant 3; device-side
                // screen rotation is not implemented (G0: explicit no-op arm)
                Log.d(TAG, "Rotate control event (not handled on device)")
            }
            4 -> { // Rekey
                if (data.size < 8) return
                val newEpoch = ByteBuffer.wrap(data, 4, 4).order(ByteOrder.LITTLE_ENDIAN).int
                handleRekey(newEpoch)
            }
            5 -> { // Clipboard — C3 (Direction B): desktop→device text seed.
                // Length + strict-UTF-8 validation runs BEFORE setPrimaryClip
                // (fail closed); malformed payloads are dropped without ever
                // reaching the binder. The text itself is never logged.
                val text = parseClipboardText(data) ?: run {
                    Log.w(TAG, "Clipboard control event dropped: malformed payload")
                    return
                }
                setClipboardText(context, text)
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
            // BouncyCastle". Same code path as companion-apk's CryptoHelper.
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
        val wire = buildVideoWireFrame(seq, ts, w, h, keyframe, encryptedData)

        if (!writeQueue.offer(wire)) {
            Log.w(TAG, "sendFrame: write queue full, dropping frame seq=$seq")
        }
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
        seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, encryptedData: ByteArray
    ): ByteArray {
        val payload = buildVideoFramePayload(seq, ts, w, h, keyframe, encryptedData)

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
     * VideoFrame: [8B seq][8B timestamp_us][1B codec=0][1B keyframe][4B width][4B height]
     *             [8B data_len][data][16B tag]
     */
    private fun buildVideoFramePayload(
        seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, encryptedData: ByteArray
    ): ByteArray {
        // encryptedData is ciphertext + 16-byte tag appended by encryptIfNeeded
        val ciphertext = encryptedData.copyOfRange(0, encryptedData.size - 16)
        val tag = encryptedData.copyOfRange(encryptedData.size - 16, encryptedData.size)

        val buf = ByteBuffer.allocate(4 + 8 + 8 + 1 + 1 + 4 + 4 + 8 + ciphertext.size + 16)
            .order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(FRAME_PAYLOAD_VIDEO_VARIANT)   // bincode u32 variant (Video = 0)
        buf.putLong(seq)                          // VideoFrame.seq
        buf.putLong(ts)                           // VideoFrame.timestamp_us
        buf.put(CODEC_H264)                       // VideoFrame.codec = 0
        buf.put(if (keyframe) 1.toByte() else 0)  // VideoFrame.is_keyframe
        buf.putInt(w)                             // VideoFrame.width
        buf.putInt(h)                             // VideoFrame.height
        buf.putLong(ciphertext.size.toLong())     // Ciphertext.data len (bincode Vec<u8> = u64)
        buf.put(ciphertext)                       // Ciphertext.data
        buf.put(tag)                              // Ciphertext.tag (16 bytes)
        return buf.array()
    }

    private fun encryptIfNeeded(nalData: ByteArray, seq: Long): ByteArray? {
        val key = sessionKey ?: return null
        if (Build.VERSION.SDK_INT < 28) return null

        return try {
            val nonce = buildWireNonce(epoch, seq, 1)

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
        currentPeerPubKey = null
        controlAuthorized = false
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

    companion object {
        private const val TAG = "OpenMirrorSocket"
        private val AAD = "openmirror-video".toByteArray()
        private val CONTROL_AAD = "openmirror-control".toByteArray()

        // G1: envelope frame type carrying the desktop display name; Rust's
        // SESSION_INFO_FRAME_TYPE. Peers that predate it ignore unknown types.
        private const val FRAME_TYPE_SESSION_INFO: Int = 0x05

        // Frame codec constants — G0 wire repair: bincode serializes enum
        // discriminants as u32 *declaration indices* (0-based), and
        // FrameType::VideoFrame / FramePayload::Video are both declared first.
        private const val FRAME_TYPE_VIDEO: Int = 0
        private const val FRAME_PAYLOAD_VIDEO_VARIANT: Int = 0
        private const val STREAM_ID_VIDEO: Int = 1
        private const val CODEC_H264: Byte = 0
    }
}
