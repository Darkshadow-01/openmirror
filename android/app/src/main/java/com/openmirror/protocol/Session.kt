package com.openmirror.protocol

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

private const val FRAME_AAD_DOMAIN: String = "openmirror-v1-frame"
private const val ENVELOPE_SEQ_LEN: Int = 8
private const val MAX_ENVELOPE_PAYLOAD: Int = MAX_FRAME_SIZE
private const val MAX_PLAINTEXT_LEN: Int = MAX_FRAME_SIZE - ENVELOPE_SEQ_LEN - TAG_LEN

class SessionKeys(
    val hostToCompanion: EncryptionKey,
    val companionToHost: EncryptionKey,
) {
    fun keyForDirection(direction: Direction): EncryptionKey =
        when (direction) {
            Direction.HOST_TO_COMPANION -> hostToCompanion
            Direction.COMPANION_TO_HOST -> companionToHost
        }

    companion object {
        fun derive(sharedSecret: ByteArray): SessionKeys {
            val (d2s, s2d) = deriveSessionKeys(sharedSecret)
            return SessionKeys(hostToCompanion = s2d, companionToHost = d2s)
        }
    }
}

enum class Direction(val streamId: Int) {
    HOST_TO_COMPANION(1),
    COMPANION_TO_HOST(2);

    fun code(): Int = streamId

    fun opposite(): Direction =
        if (this == HOST_TO_COMPANION) COMPANION_TO_HOST else HOST_TO_COMPANION

    companion object {
        fun outgoing(role: Role): Direction =
            if (role == Role.HOST) HOST_TO_COMPANION else COMPANION_TO_HOST

        fun incoming(role: Role): Direction = outgoing(role).opposite()
    }
}

private fun writeU64Le(value: ULong): ByteArray =
    ByteArray(8) { i -> ((value shr (i * 8)) and 0xFFuL).toByte() }

private fun readU64Le(bytes: ByteArray, offset: Int): ULong {
    var value = 0uL
    for (i in 7 downTo 0) {
        value = (value shl 8) or (bytes[offset + i].toULong() and 0xFFuL)
    }
    return value
}

private fun frameAad(kind: FrameKind, direction: Direction, seq: ULong): ByteArray =
    FRAME_AAD_DOMAIN.toByteArray(Charsets.UTF_8) +
        byteArrayOf(kind.code.toByte(), direction.code().toByte()) +
        writeU64Le(seq)

class EncryptedSession(
    private val keys: SessionKeys,
    private val localRole: Role,
) {
    private var sendSeq: ULong = 0uL
    private val replay = ReplayGuard()

    fun seal(frame: Frame): Frame {
        if (frame.payload.size > MAX_PLAINTEXT_LEN) {
            throw ProtocolException("frame too large: ${frame.payload.size} bytes")
        }
        if (sendSeq == ULong.MAX_VALUE) {
            throw ProtocolException("sequence number exhausted")
        }
        val seq = sendSeq + 1uL
        val direction = Direction.outgoing(localRole)
        val key = keys.keyForDirection(direction)
        val nonce = Nonce.fromSeqAndStream(seq, direction.streamId)
        val aad = frameAad(frame.kind, direction, seq)
        val ciphertext = encrypt(key, nonce, aad, frame.payload)
        val payload = writeU64Le(seq) + ciphertext.data + ciphertext.tag
        sendSeq = seq
        return Frame(frame.kind, payload)
    }

    fun open(frame: Frame): Frame {
        if (frame.payload.size > MAX_ENVELOPE_PAYLOAD) {
            throw ProtocolException("frame too large: ${frame.payload.size} bytes")
        }
        if (frame.payload.size < ENVELOPE_SEQ_LEN + TAG_LEN) {
            throw ProtocolException("malformed frame: encrypted frame is too short")
        }
        val seq = readU64Le(frame.payload, 0)
        val dataEnd = frame.payload.size - TAG_LEN
        val ciphertext = Ciphertext(
            frame.payload.copyOfRange(ENVELOPE_SEQ_LEN, dataEnd),
            frame.payload.copyOfRange(dataEnd, frame.payload.size),
        )
        val direction = Direction.incoming(localRole)
        val key = keys.keyForDirection(direction)
        val nonce = Nonce.fromSeqAndStream(seq, direction.streamId)
        val aad = frameAad(frame.kind, direction, seq)
        val plaintext = decrypt(key, nonce, aad, ciphertext)
        if (!replay.check(seq, direction.streamId, 0)) {
            throw ProtocolException("replayed or rolled back frame")
        }
        return Frame(frame.kind, plaintext)
    }
}

sealed class SessionHandshakeMessage {
    abstract val version: Int
    abstract val role: Role

    data class Hello(
        override val version: Int,
        override val role: Role,
        val identityPublicKey: PublicKey,
        val ephemeralPublicKey: PublicKey,
        val deviceName: String? = null,
    ) : SessionHandshakeMessage()

    data class Response(
        override val version: Int,
        override val role: Role,
        val identityPublicKey: PublicKey,
        val ephemeralPublicKey: PublicKey,
    ) : SessionHandshakeMessage()

    class Confirm(
        override val version: Int,
        override val role: Role,
        keyConfirmation: ByteArray,
    ) : SessionHandshakeMessage() {
        val keyConfirmation: ByteArray = keyConfirmation.copyOf()

        override fun equals(other: Any?): Boolean =
            other is Confirm &&
                version == other.version &&
                role == other.role &&
                keyConfirmation.contentEquals(other.keyConfirmation)

        override fun hashCode(): Int {
            var result = version
            result = 31 * result + role.hashCode()
            result = 31 * result + keyConfirmation.contentHashCode()
            return result
        }
    }
}

fun encodeSessionHandshake(message: SessionHandshakeMessage): ByteArray {
    val obj = when (message) {
        is SessionHandshakeMessage.Hello -> buildJsonObject {
            put("type", "hello")
            put("version", message.version)
            put("role", message.role.jsonName)
            put("identity_public_key", b64UrlEncode(message.identityPublicKey.bytes))
            put("ephemeral_public_key", b64UrlEncode(message.ephemeralPublicKey.bytes))
            message.deviceName?.let { put("device_name", it) }
        }
        is SessionHandshakeMessage.Response -> buildJsonObject {
            put("type", "response")
            put("version", message.version)
            put("role", message.role.jsonName)
            put("identity_public_key", b64UrlEncode(message.identityPublicKey.bytes))
            put("ephemeral_public_key", b64UrlEncode(message.ephemeralPublicKey.bytes))
        }
        is SessionHandshakeMessage.Confirm -> buildJsonObject {
            put("type", "confirm")
            put("version", message.version)
            put("role", message.role.jsonName)
            put("key_confirmation", b64UrlEncode(message.keyConfirmation))
        }
    }
    return protocolJson.encodeToString(JsonObject.serializer(), obj).toByteArray(Charsets.UTF_8)
}

fun decodeSessionHandshake(bytes: ByteArray): SessionHandshakeMessage {
    val context = "serialization failed"
    val obj = parseJsonObject(bytes, context)
    val type = obj.requireString("type", context)
    val version = obj.requireInt("version", context)
    val role = Role.fromJsonName(obj.requireString("role", context))
    return when (type) {
        "hello" -> SessionHandshakeMessage.Hello(
            version,
            role,
            obj.requirePublicKey("identity_public_key", context),
            obj.requirePublicKey("ephemeral_public_key", context),
            obj.optionalString("device_name", context),
        )
        "response" -> SessionHandshakeMessage.Response(
            version,
            role,
            obj.requirePublicKey("identity_public_key", context),
            obj.requirePublicKey("ephemeral_public_key", context),
        )
        "confirm" -> SessionHandshakeMessage.Confirm(
            version,
            role,
            obj.requireBytes32("key_confirmation", context),
        )
        else -> throw ProtocolException("$context: unknown session handshake type: $type")
    }
}

private fun sessionTranscript(
    localRole: Role,
    localIdentity: PublicKey,
    localEphemeral: PublicKey,
    peerIdentity: PublicKey,
    peerEphemeral: PublicKey,
    deviceName: String?,
): ByteArray =
    when (localRole) {
        Role.HOST -> transcriptHash(
            SESSION_TRANSCRIPT_DOMAIN,
            localIdentity,
            localEphemeral,
            peerIdentity,
            peerEphemeral,
            deviceName,
        )
        Role.COMPANION -> transcriptHash(
            SESSION_TRANSCRIPT_DOMAIN,
            peerIdentity,
            peerEphemeral,
            localIdentity,
            localEphemeral,
            deviceName,
        )
    }

class SessionInitiator(
    private val identity: KeyPair,
    private val localRole: Role,
    private val peerIdentity: PublicKey,
    private val ephemeral: KeyPair = KeyPair.generate(),
    private val deviceName: String? = null,
) {
    private var peerEphemeral: PublicKey? = null
    private var staticShared: ByteArray? = null
    private var sessionKeysValue: SessionKeys? = null
    private var transcript: ByteArray? = null
    private var localConfirmed: Boolean = false
    private var peerConfirmed: Boolean = false

    fun peerIdentityValue(): PublicKey = peerIdentity

    fun hello(): SessionHandshakeMessage.Hello =
        SessionHandshakeMessage.Hello(
            PROTOCOL_VERSION,
            localRole,
            identity.public,
            ephemeral.public,
            deviceName,
        )

    fun handleResponse(response: SessionHandshakeMessage.Response) {
        if (peerEphemeral != null) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (response.version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: ${response.version}")
        }
        if (response.role != localRole.opposite()) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (response.identityPublicKey != peerIdentity) {
            throw ProtocolException("peer public key does not match pinned trust")
        }

        val ephemeralShared =
            computeSharedSecret(ephemeral.privateBytes(), response.ephemeralPublicKey)
        val static = computeSharedSecret(identity.privateBytes(), response.identityPublicKey)
        val keys = SessionKeys.derive(ephemeralShared)
        val tx = sessionTranscript(
            localRole,
            identity.public,
            ephemeral.public,
            response.identityPublicKey,
            response.ephemeralPublicKey,
            deviceName,
        )
        peerEphemeral = response.ephemeralPublicKey
        staticShared = static
        sessionKeysValue = keys
        transcript = tx
    }

    fun confirm(): SessionHandshakeMessage.Confirm {
        val shared = staticShared ?: throw ProtocolException("handshake is not complete")
        val tx = transcript ?: throw ProtocolException("handshake is not complete")
        if (localConfirmed) throw ProtocolException("unexpected message for current handshake state")
        val mac = confirmMac(shared, tx, localRole, true)
        localConfirmed = true
        return SessionHandshakeMessage.Confirm(PROTOCOL_VERSION, localRole, mac)
    }

    fun handleConfirm(confirm: SessionHandshakeMessage.Confirm) {
        val shared = staticShared ?: throw ProtocolException("handshake is not complete")
        val tx = transcript ?: throw ProtocolException("handshake is not complete")
        if (peerConfirmed) throw ProtocolException("unexpected message for current handshake state")
        if (confirm.version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: ${confirm.version}")
        }
        if (confirm.role != localRole.opposite()) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (!verifyConfirmMac(shared, tx, confirm.role, true, confirm.keyConfirmation)) {
            throw ProtocolException("key confirmation failed")
        }
        peerConfirmed = true
    }

    fun isComplete(): Boolean = localConfirmed && peerConfirmed

    fun sessionKeys(): SessionKeys {
        if (!isComplete()) throw ProtocolException("handshake is not complete")
        return sessionKeysValue ?: throw ProtocolException("handshake is not complete")
    }
}

class SessionResponder(
    private val identity: KeyPair,
    private val localRole: Role,
    private val ephemeral: KeyPair = KeyPair.generate(),
) {
    private var peer: TrustedPeer? = null
    private var staticShared: ByteArray? = null
    private var sessionKeysValue: SessionKeys? = null
    private var transcript: ByteArray? = null
    private var localConfirmed: Boolean = false
    private var peerConfirmed: Boolean = false

    fun peer(): TrustedPeer? = peer

    fun handleHello(
        hello: SessionHandshakeMessage.Hello,
        trust: TrustStore,
    ): SessionHandshakeMessage.Response {
        if (peer != null) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (hello.version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: ${hello.version}")
        }
        if (hello.role != localRole.opposite()) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        val record = trust.get(hello.identityPublicKey)
            ?: throw ProtocolException("peer is not trusted")

        val ephemeralShared =
            computeSharedSecret(ephemeral.privateBytes(), hello.ephemeralPublicKey)
        val static = computeSharedSecret(identity.privateBytes(), hello.identityPublicKey)
        val keys = SessionKeys.derive(ephemeralShared)
        val tx = sessionTranscript(
            localRole,
            identity.public,
            ephemeral.public,
            hello.identityPublicKey,
            hello.ephemeralPublicKey,
            hello.deviceName,
        )
        peer = record
        staticShared = static
        sessionKeysValue = keys
        transcript = tx
        return SessionHandshakeMessage.Response(
            PROTOCOL_VERSION,
            localRole,
            identity.public,
            ephemeral.public,
        )
    }

    fun confirm(): SessionHandshakeMessage.Confirm {
        val shared = staticShared ?: throw ProtocolException("handshake is not complete")
        val tx = transcript ?: throw ProtocolException("handshake is not complete")
        if (localConfirmed) throw ProtocolException("unexpected message for current handshake state")
        val mac = confirmMac(shared, tx, localRole, true)
        localConfirmed = true
        return SessionHandshakeMessage.Confirm(PROTOCOL_VERSION, localRole, mac)
    }

    fun handleConfirm(confirm: SessionHandshakeMessage.Confirm) {
        val shared = staticShared ?: throw ProtocolException("handshake is not complete")
        val tx = transcript ?: throw ProtocolException("handshake is not complete")
        if (peerConfirmed) throw ProtocolException("unexpected message for current handshake state")
        if (confirm.version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: ${confirm.version}")
        }
        if (confirm.role != localRole.opposite()) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (!verifyConfirmMac(shared, tx, confirm.role, true, confirm.keyConfirmation)) {
            throw ProtocolException("key confirmation failed")
        }
        peerConfirmed = true
    }

    fun isComplete(): Boolean = localConfirmed && peerConfirmed

    fun sessionKeys(): SessionKeys {
        if (!isComplete()) throw ProtocolException("handshake is not complete")
        return sessionKeysValue ?: throw ProtocolException("handshake is not complete")
    }
}

enum class SessionState {
    DISCONNECTED,
    PAIRING,
    CONNECTING,
    CONNECTED,
    RECONNECTING,
}

class SessionStateMachine {
    var state: SessionState = SessionState.DISCONNECTED
        private set
    var peer: PublicKey? = null
        private set

    fun canSendControl(): Boolean = state == SessionState.CONNECTED

    fun beginPairing() {
        if (state != SessionState.DISCONNECTED) {
            throw ProtocolException("invalid session state transition")
        }
        state = SessionState.PAIRING
        peer = null
    }

    fun pairingFailed() {
        if (state != SessionState.PAIRING) {
            throw ProtocolException("invalid session state transition")
        }
        state = SessionState.DISCONNECTED
        peer = null
    }

    fun pairingSucceeded(peer: PublicKey) {
        if (state != SessionState.PAIRING) {
            throw ProtocolException("invalid session state transition")
        }
        state = SessionState.CONNECTED
        this.peer = peer
    }

    fun beginConnect(peer: PublicKey, trust: TrustStore) {
        if (!trust.contains(peer)) {
            throw ProtocolException("peer is not trusted")
        }
        if (state != SessionState.DISCONNECTED && state != SessionState.RECONNECTING) {
            throw ProtocolException("invalid session state transition")
        }
        state = SessionState.CONNECTING
        this.peer = peer
    }

    fun connected() {
        if (state != SessionState.CONNECTING && state != SessionState.RECONNECTING) {
            throw ProtocolException("invalid session state transition")
        }
        state = SessionState.CONNECTED
    }

    fun connectFailed() {
        if (state != SessionState.CONNECTING && state != SessionState.RECONNECTING) {
            throw ProtocolException("invalid session state transition")
        }
        state = if (peer != null) SessionState.RECONNECTING else SessionState.DISCONNECTED
    }

    fun connectionLost() {
        if (state == SessionState.CONNECTED) {
            state = SessionState.RECONNECTING
        }
    }

    fun disconnect() {
        state = SessionState.DISCONNECTED
        peer = null
    }

    fun forgetPeer(peer: PublicKey) {
        if (this.peer == peer) {
            this.peer = null
            state = SessionState.DISCONNECTED
        }
    }
}
