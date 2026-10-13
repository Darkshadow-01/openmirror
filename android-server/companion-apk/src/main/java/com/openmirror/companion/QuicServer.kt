package com.openmirror.companion

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.PersistableBundle
import android.util.Log
import android.util.Base64
import java.io.InputStream
import java.io.OutputStream
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.PrivateKey
import java.security.SecureRandom
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.util.Date
import java.util.concurrent.atomic.AtomicLong
import javax.net.ssl.KeyManagerFactory
import tech.kwik.core.QuicConnection
import tech.kwik.core.QuicStream
import tech.kwik.core.server.ApplicationProtocolConnection
import tech.kwik.core.server.ApplicationProtocolConnectionFactory
import tech.kwik.core.server.ServerConnector

/**
 * One parsed desktop→device control frame (the [4B length prefix] has
 * already been stripped by the caller). G0: `ciphertext_len` is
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
 * are ignored.
 */
internal fun parseControlWire(frameData: ByteArray, frameType: Int = 0x03): ControlWire? {
    if (frameData.size < 24) return null
    val buf = ByteBuffer.wrap(frameData).order(ByteOrder.LITTLE_ENDIAN)
    if (buf.int != frameType) return null
    val epoch = buf.int
    val seq = buf.long
    val streamId = buf.int
    val cipherLen = buf.int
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
 * Parsed bincode `ControlEvent::Key` body — wire spec is
 * crates/core/src/protocol/control.rs:
 * `KeyEvent { keycode: u32, action: KeyAction, character: Option<char>,
 * modifiers: u32, timestamp_us: u64 }`.
 */
internal data class ParsedKeyEvent(
    val keycode: Int,
    val action: Int,
    val character: Int?,
    val modifiers: Int,
    val timestampUs: Long,
)

/**
 * Parse one Key-arm payload from bincode bytes, starting AFTER the 4B LE
 * ControlEvent variant tag the caller already consumed (Key = variant 1).
 *
 * Bincode 1.x default config (little-endian, fixed-width) field widths, each
 * confirmed against control.rs types:
 *   keycode      u32            → 4B LE
 *   action       KeyAction enum → 4B LE u32 variant tag (Down=0, Up=1)
 *   character    Option<char>   → 1B tag (0=None / 1=Some) + char as 4B LE u32
 *   modifiers    u32            → 4B LE
 *   timestamp_us u64            → 8B LE
 *
 * The old parse read the Option tag as a 4B int — a 3-byte offset drift that
 * desynced the arm (None-case underflowed the buffer so injectKey never ran;
 * Some-case read garbage modifiers/timestamp).
 */
internal fun parseKeyControlEvent(buf: ByteBuffer): ParsedKeyEvent {
    val keycode = buf.int
    val action = buf.int
    val optionTag = buf.get().toInt() and 0xFF
    if (optionTag != 0 && optionTag != 1) {
        throw IllegalArgumentException("bad bincode Option<char> tag: $optionTag")
    }
    val character = if (optionTag == 1) buf.int else null
    val modifiers = buf.int
    val timestampUs = buf.long
    return ParsedKeyEvent(keycode, action, character, modifiers, timestampUs)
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
 * `[4B LE variant=5][8B LE UTF-8 byte length][bytes]` (whole plaintext from
 * offset 0, unlike the Key arm which continues a consumed variant tag).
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
 * manifest permissions. minSdk 26 covers `ClipDescription.extras` (API 24);
 * from API 33 the platform constant is used, below that its literal value
 * `android.content.extra.IS_SENSITIVE`.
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
        val sensitiveKey =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                ClipDescription.EXTRA_IS_SENSITIVE
            } else {
                "android.content.extra.IS_SENSITIVE"
            }
        clip.description.extras = PersistableBundle().apply {
            putBoolean(sensitiveKey, true)
        }
        manager.setPrimaryClip(clip)
    } catch (e: Exception) {
        // Exception CLASS only — a message could echo payload bytes.
        Log.w(CLIP_TAG, "setPrimaryClip failed: ${e.javaClass.simpleName}")
    }
}

/**
 * F4②: post-AEAD replay window for the control stream.
 *
 * Rust puts control (0x03) and G1 session-info (0x05) frames on ONE ordered
 * stream, so both share a single (epoch, seq) sequence and one window:
 *  (a) `epoch < lastEpoch` is rejected — the window never regresses;
 *  (b) within an epoch, `seq <= lastSeq` is rejected;
 *  (c) callers [advance] ONLY after a successful AEAD open — a failed check
 *      or failed decrypt never moves the window, so a forged frame with a
 *      huge seq can't freeze legitimate control;
 *  (d) callers [reset] when a new handshake installs fresh keys (epoch
 *      restarts at 0 with a fresh keypair — a stale watermark must neither
 *      reject the new session's early frames nor leak across sessions).
 *
 * Synchronized because the handshake thread resets while the control-stream
 * reader checks/advances; kept small so ReplayWindowTest pins every rule.
 */
internal class ControlReplayWindow {
    private var lastEpoch: Int = -1
    private var lastSeq: Long = -1

    @Synchronized
    fun accepts(epoch: Int, seq: Long): Boolean =
        epoch > lastEpoch || (epoch == lastEpoch && seq > lastSeq)

    @Synchronized
    fun advance(epoch: Int, seq: Long) {
        lastEpoch = epoch
        lastSeq = seq
    }

    @Synchronized
    fun reset() {
        lastEpoch = -1
        lastSeq = -1
    }
}

/**
 * QUIC server for WiFi mirroring.
 * Uses kwik library (tech.kwik:kwik) for the QUIC protocol.
 * Sends bincode-encoded Frame structs matching the Rust wire protocol.
 * Performs X25519 E2E encryption handshake after QUIC connection.
 */
class MirrorQuicServer(private val port: Int, private val context: Context? = null) {
    private var connector: ServerConnector? = null
    @Volatile private var running = false
    private val frameSeq = AtomicLong(0)

    // E2E encryption state (established during handshake)
    @Volatile private var txKey: ByteArray? = null
    @Volatile private var rxKey: ByteArray? = null
    @Volatile private var sharedSecret: ByteArray? = null
    @Volatile private var epoch: Int = 0
    @Volatile private var prevTxKey: ByteArray? = null
    @Volatile private var prevRxKey: ByteArray? = null
    @Volatile private var sas: String? = null

    // P1b: device-side authorization state for the current connection.
    @Volatile private var currentPeerPubKey: ByteArray? = null
    @Volatile private var controlAuthorized: Boolean = false
    // G1: display name received before trust was confirmed — surfaced through
    // onSessionInfo only once the user pins the desktop (post-TOFU).
    @Volatile private var pendingSessionName: String? = null

    // F4②: replay window for the control stream — shared by control (0x03)
    // and session-info (0x05): same ordered stream, same epoch/seq space.
    private val controlReplay = ControlReplayWindow()

    @Volatile private var currentVideoOutputStream: OutputStream? = null

    fun start() {
        try {
            val keyPair = TlsCertHelper.loadOrGenerate() ?: run {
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
        sas = ""
        currentPeerPubKey = null
        controlAuthorized = false
        pendingSessionName = null
        // F4② (d): no session ⇒ no watermark — never leak one across restarts.
        controlReplay.reset()
        onDisconnected?.invoke()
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
            val e = epoch
            val encrypted = CryptoHelper.encryptEpoch(key, e, seq, 1, CryptoHelper.VIDEO_AAD.toByteArray(), frame)
                ?: run {
                    Log.w(TAG, "sendVideoFrame: encryption failed, dropping frame")
                    return
                }
            val wireFrame = buildEncryptedVideoFrame(seq, timestampUs, 1, width, height, isKeyframe, encrypted)
            os.write(wireFrame)
            os.flush()
        } catch (e: Exception) {
            Log.e(TAG, "Send frame error", e)
        }
    }

    var onBitrateHint: ((Int) -> Unit)? = null
    var onConnected: ((String?, Boolean) -> Unit)? = null  // (sas, trusted)
    var onDisconnected: (() -> Unit)? = null
    // G1: desktop display name, fired only post-TOFU-trust.
    var onSessionInfo: ((String) -> Unit)? = null

    /**
     * P1b: pin the current handshake peer as trusted and enable control
     * dispatch. Called only after the user explicitly confirms the SAS
     * on-device (MirrorService notification action). Fail closed when no peer
     * is connected or no Context was provided.
     */
    fun trustCurrentDesktop(): Boolean {
        val peer = currentPeerPubKey
        val ctx = context
        if (peer == null || ctx == null) {
            Log.w(TAG, "trustCurrentDesktop: no connected peer or no context")
            return false
        }
        trustDesktop(ctx, peer)
        controlAuthorized = true
        Log.i(TAG, "Desktop pinned after explicit confirmation; control dispatch enabled")
        // G1: surface a display name that arrived before trust was confirmed.
        pendingSessionName?.let { name ->
            pendingSessionName = null
            onSessionInfo?.invoke(name)
        }
        return true
    }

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

            // Wire format: [4B frame_type][4B epoch][8B seq][4B stream_id][4B ciphertext_len][ciphertext][16B tag]
            try {
                // G1: frame_type 0x05 carries the desktop display name
                // ("in use by …") — same envelope, same key, same seq space.
                if (frameData.size >= 4 &&
                    ByteBuffer.wrap(frameData, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int == FRAME_TYPE_SESSION_INFO
                ) {
                    handleSessionInfoFrame(frameData)
                    continue
                }
                val wire = parseControlWire(frameData)
                if (wire == null) {
                    Log.w(TAG, "Malformed or unknown control frame dropped")
                    continue
                }

                // F4②: replay-gated decrypt BEFORE dispatch (gate runs before
                // either dispatch site — this one and session-info below).
                val plaintext = decryptGated(wire, "control")
                if (plaintext != null) {
                    handleDecryptedControlEvent(plaintext)
                }
            } catch (e: Exception) {
                Log.e(TAG, "Failed to decrypt control frame", e)
            }
        }
        if (running) {
            Log.i(TAG, "Control stream closed, peer disconnected")
            // P1b: the peer is gone — drop authorization immediately. Without
            // this, controlAuthorized stayed true into the NEXT handshake's
            // key-install window and an untrusted desktop's frames would
            // dispatch (fail-open gate the G1 session-info path relies on).
            currentPeerPubKey = null
            controlAuthorized = false
            pendingSessionName = null
            onDisconnected?.invoke()
        }
    }

    /**
     * G1: desktop display name — frame_type 0x05, same envelope/key as
     * control. Reaches onSessionInfo only after TOFU trust: an untrusted
     * desktop must not label itself on the device screen until the user
     * confirms the SAS pin.
     */
    private fun handleSessionInfoFrame(frameData: ByteArray) {
        try {
            val wire = parseControlWire(frameData, FRAME_TYPE_SESSION_INFO) ?: run {
                Log.w(TAG, "Malformed session-info frame dropped")
                return
            }
            val plaintext = decryptGated(wire, "session-info")
                ?: return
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
            Log.e(TAG, "Session-info decrypt/parse failed", e)
        }
    }

    private fun handleHandshakeStream(stream: QuicStream, quicConnection: QuicConnection) {
        // P1b: every handshake starts untrusted — keys are installed below
        // before `controlAuthorized` is recomputed, so a leftover `true` from
        // a previous session would dispatch the new peer's frames.
        controlAuthorized = false
        currentPeerPubKey = null
        pendingSessionName = null
        // F1/appsec: accept-time key + window clear (mirrors server-apk's
        // accept() and F4④'s intent) — a stale rxKey/watermark from the
        // previous connection must not survive into this connection's
        // pre-install window. Until the install below, incoming control
        // frames fail closed ("No rxKey") and the replay watermark starts
        // fresh; previously only stop() cleared these, so the defense held
        // incidentally (P1b gate) rather than by construction.
        txKey = null
        rxKey = null
        sharedSecret = null
        epoch = 0
        controlReplay.reset()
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
            val secret = CryptoHelper.computeSharedSecret(localKp.privateKey, peerPub)
            val (d2sKey, s2dKey) = CryptoHelper.deriveSessionKeys(secret)

            txKey = s2dKey
            rxKey = d2sKey
            sharedSecret = secret
            epoch = 0
            // F4② (d): fresh keys install ⇒ fresh window. Epoch restarts at 0
            // with a fresh keypair, so a stale watermark from the previous
            // session must not reject this session's early frames nor leak
            // across sessions.
            controlReplay.reset()

            val localFp = CryptoHelper.computeFingerprint(localPub)
            val peerFp = CryptoHelper.computeFingerprint(peerPub)
            val combinedFp = CryptoHelper.computeCombinedFingerprint(localFp, peerFp)
            sas = CryptoHelper.fingerprintToSas(combinedFp)
            Log.i(TAG, "E2E handshake complete, SAS: $sas")

            // TOFU: check if desktop is already trusted. P1b: this flag now
            // gates control dispatch (not just the status text).
            currentPeerPubKey = peerPub
            pendingSessionName = null
            val trusted = context != null && isDesktopTrusted(context, peerPub)
            controlAuthorized = trusted
            if (trusted) {
                Log.i(TAG, "Desktop trusted (TOFU pin match); control dispatch enabled")
            } else {
                Log.w(TAG, "Desktop not trusted — control dispatch DISABLED until on-device confirmation")
            }
            onConnected?.invoke(sas, trusted)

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
        // P1b gate: same authorization guard as handleDecryptedControlEvent —
        // this FrameCodec path is currently unreached, but must never dispatch
        // input ungated if it is wired up later.
        // F4②: the replay window gates frames in decryptGated BEFORE the live
        // dispatch (handleDecryptedControlEvent). This legacy path carries no
        // (epoch, seq) envelope, so it must never be wired up without routing
        // its frames through decryptGated first — see ControlReplayWindow.
        if (!controlAuthorized) {
            Log.w(TAG, "Control event refused: desktop not authorized (TOFU pin missing or mismatch)")
            return
        }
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

    /**
     * F4②: replay-gate then decrypt — shared by control (0x03) and
     * session-info (0x05). Both ride the same ordered control stream and the
     * same epoch/seq space, so both pass ONE [ControlReplayWindow]; the gate
     * runs before any dispatch, and the window advances only after AEAD
     * verify so a forged frame can never move it.
     */
    private fun decryptGated(wire: ControlWire, what: String): ByteArray? {
        if (!controlReplay.accepts(wire.epoch, wire.seq)) {
            Log.w(TAG, "Replay rejected on $what: epoch=${wire.epoch} seq=${wire.seq}")
            return null
        }
        val plaintext = decryptWithEpoch(wire.epoch, wire.seq, wire.streamId, wire.ciphertext, wire.tag)
            ?: return null
        // Only a frame that authenticated advances the replay window.
        controlReplay.advance(wire.epoch, wire.seq)
        return plaintext
    }

    /**
     * Decrypt control frame with epoch-aware key selection and nonce.
     * Falls back to previous key during grace window.
     */
    private fun decryptWithEpoch(frameEpoch: Int, seq: Long, streamId: Int, ciphertext: ByteArray, tag: ByteArray): ByteArray? {
        val currentEpoch = epoch
        val key: ByteArray
        val ep: Int
        when {
            frameEpoch == currentEpoch -> {
                key = rxKey ?: run { Log.w(TAG, "No rxKey"); return null }
                ep = currentEpoch
            }
            frameEpoch == currentEpoch - 1 && prevRxKey != null -> {
                key = prevRxKey!!
                ep = frameEpoch
            }
            else -> {
                Log.w(TAG, "Unknown epoch: $frameEpoch (current=$currentEpoch)")
                return null
            }
        }
        return CryptoHelper.decryptEpoch(key, ep, seq, streamId, CryptoHelper.CONTROL_AAD.toByteArray(), CryptoHelper.EncryptedData(ciphertext, tag))
    }

    /**
     * Parse and dispatch a decrypted ControlEvent from plaintext bytes.
     * Wire format: bincode u32 variant tag + variant fields (matches Rust ControlEvent).
     * Variant order: 0=Touch, 1=Key, 2=Scroll, 3=Rotate, 4=Rekey, 5=Clipboard
     * (0..=4 frozen, C3 appended Clipboard = 5).
     */
    private fun handleDecryptedControlEvent(plaintext: ByteArray) {
        // P1b gate: refuse ALL control events (incl. rekey) from an
        // unauthorized peer. Requires a matching TOFU pin plus on-device
        // confirmation — fail closed.
        if (!controlAuthorized) {
            Log.w(TAG, "Control event refused: desktop not authorized (TOFU pin missing or mismatch)")
            return
        }
        try {
            val buf = ByteBuffer.wrap(plaintext).order(ByteOrder.LITTLE_ENDIAN)
            val variant = buf.int
            when (variant) {
                0 -> { // Touch
                    val pointerId = buf.int
                    val action = buf.int
                    val x = buf.float
                    val y = buf.float
                    val pressure = buf.float
                    val ts = buf.long
                    InputInjector.injectTouch(action, x, y)
                }
                1 -> { // Key — bincode per control.rs: u32 keycode, u32
                    // KeyAction tag, Option<char> (1B tag + u32 char),
                    // u32 modifiers, u64 timestamp_us
                    val key = parseKeyControlEvent(buf)
                    InputInjector.injectKey(key.keycode, key.action)
                }
                2 -> { // Scroll
                    val hscroll = buf.float
                    val vscroll = buf.float
                    val ts = buf.long
                    InputInjector.injectScroll(hscroll, vscroll)
                }
                3 -> { // Rotate — device-side screen rotation not
                    // implemented (G0: explicit no-op arm)
                    Log.d(TAG, "Rotate control event (not handled on device)")
                }
                4 -> { // Rekey
                    val newEpoch = buf.int
                    handleRekey(newEpoch)
                }
                5 -> { // Clipboard — C3 (Direction B): desktop→device text
                    // seed. Re-reads the whole plaintext (offset 0); length +
                    // strict-UTF-8 validation runs BEFORE setPrimaryClip (fail
                    // closed), and the text itself is never logged.
                    val text = parseClipboardText(plaintext) ?: run {
                        Log.w(TAG, "Clipboard control event dropped: malformed payload")
                        return
                    }
                    setClipboardText(context, text)
                }
                else -> Log.w(TAG, "Unknown control event variant: $variant")
            }
        } catch (e: Exception) {
            Log.e(TAG, "Failed to parse decrypted control event", e)
        }
    }

    /**
     * Handle Rekey event from desktop: rotate keys to new epoch.
     */
    private fun handleRekey(newEpoch: Int) {
        val secret = sharedSecret
        if (secret == null) {
            Log.w(TAG, "Rekey: no shared secret")
            return
        }
        val (newD2s, newS2d) = CryptoHelper.deriveSessionKeysEpoch(secret, newEpoch)
        // Shift current → previous, install new as current
        prevTxKey = txKey
        prevRxKey = rxKey
        txKey = newS2d
        rxKey = newD2s
        epoch = newEpoch
        Log.i(TAG, "Rotated to epoch $newEpoch")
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

    /**
     * Build the complete wire frame for one video frame — G0 wire repair,
     * byte-identical to Rust `bincode::serialize(Frame)` + 4B LE length prefix:
     * [4B LE len][frame_type u32 = serde variant index 0][seq u64]
     * [timestamp_us u64][stream_id u32][FramePayload::Video u32 variant 0]
     * [VideoFrame fields][Ciphertext: data.len **u64** + data + 16B tag].
     *
     * Internal so WireVectorTest can assert these bytes against the
     * Rust-generated vector in crypto-vectors.json.
     */
    internal fun buildEncryptedVideoFrame(
        seq: Long,
        timestampUs: Long,
        streamId: Int,
        width: Int,
        height: Int,
        isKeyframe: Boolean,
        encrypted: CryptoHelper.EncryptedData
    ): ByteArray {
        val totalSize = 4 + 8 + 8 + 4 + 4 + 8 + 8 + 1 + 1 + 4 + 4 + 8 + encrypted.data.size + 16
        val buf = ByteBuffer.allocate(totalSize).order(ByteOrder.LITTLE_ENDIAN)

        buf.putInt(FrameCodec.BINCODE_FRAME_TYPE_VIDEO) // frame_type: bincode u32 variant = 0
        buf.putLong(seq)
        buf.putLong(timestampUs)
        buf.putInt(streamId)

        buf.putInt(FrameCodec.BINCODE_PAYLOAD_VIDEO) // FramePayload::Video: bincode u32 variant = 0

        buf.putLong(seq)
        buf.putLong(timestampUs)
        buf.put(FrameCodec.CODEC_H264)
        buf.put(if (isKeyframe) 1.toByte() else 0.toByte())
        buf.putInt(width)
        buf.putInt(height)

        buf.putLong(encrypted.data.size.toLong()) // Ciphertext.data len (bincode Vec<u8> = u64)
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
        const val PREFS_NAME = "openmirror_trusted"
        private const val KEY_TRUSTED_DESKTOP = "trusted_desktop_pubkey"
        // G1: envelope frame type carrying the desktop display name; Rust's
        // SESSION_INFO_FRAME_TYPE. Peers that predate it ignore unknown types.
        const val FRAME_TYPE_SESSION_INFO: Int = 0x05

        /**
         * Pure authorization decision (P1b): true only when a stored pin exists
         * and equals the peer key. Constant-time compare; no Android calls so
         * it is JVM-unit-tested (PeerTrustGateTest).
         */
        fun pinMatches(storedPin: ByteArray?, peerPub: ByteArray?): Boolean {
            if (storedPin == null || storedPin.isEmpty()) return false
            if (peerPub == null || peerPub.isEmpty()) return false
            return MessageDigest.isEqual(storedPin, peerPub)
        }

        /**
         * Check if a desktop's E25519 public key is trusted (TOFU).
         */
        fun isDesktopTrusted(context: Context, desktopPubkey: ByteArray): Boolean {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            val stored = prefs.getString(KEY_TRUSTED_DESKTOP, null) ?: return false
            val storedBytes = Base64.decode(stored, Base64.NO_WRAP)
            return pinMatches(storedBytes, desktopPubkey)
        }

        /**
         * Trust a desktop by storing its E25519 public key.
         */
        fun trustDesktop(context: Context, desktopPubkey: ByteArray) {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            prefs.edit()
                .putString(KEY_TRUSTED_DESKTOP, Base64.encodeToString(desktopPubkey, Base64.NO_WRAP))
                .apply()
            Log.i(TAG, "Desktop trusted and persisted")
        }

        /**
         * Remove trusted desktop (forget).
         */
        fun forgetDesktop(context: Context) {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            prefs.edit().remove(KEY_TRUSTED_DESKTOP).apply()
            Log.i(TAG, "Desktop trust removed")
        }
    }
}
