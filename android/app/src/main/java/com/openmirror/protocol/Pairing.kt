package com.openmirror.protocol

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

const val PROTOCOL_VERSION: Int = 1
const val PAIRING_TOKEN_LEN: Int = 16
const val DEFAULT_PAIRING_TTL_SECS: Long = 120
const val MAX_PAIRING_TTL_SECS: Long = 300

internal const val AUTH_LEN: Int = 32
internal const val PAIRING_TRANSCRIPT_DOMAIN: String = "openmirror-v1-pairing-transcript"
internal const val SESSION_TRANSCRIPT_DOMAIN: String = "openmirror-v1-session-transcript"
internal const val TOKEN_PROOF_DOMAIN: String = "openmirror-v1-token-proof"
internal const val CONFIRM_DOMAIN: String = "openmirror-v1-confirm"

enum class Role(val code: Int, val jsonName: String) {
    HOST(0, "host"),
    COMPANION(1, "companion");

    fun opposite(): Role = if (this == HOST) COMPANION else HOST

    companion object {
        fun fromJsonName(name: String): Role =
            entries.firstOrNull { it.jsonName == name }
                ?: throw ProtocolException("serialization failed: invalid role: $name")
    }
}

internal fun sha256(data: ByteArray): ByteArray =
    MessageDigest.getInstance("SHA-256").digest(data)

internal fun hmacSha256(key: ByteArray, message: ByteArray): ByteArray {
    val mac = Mac.getInstance("HmacSHA256")
    mac.init(SecretKeySpec(key, "HmacSHA256"))
    return mac.doFinal(message)
}

internal fun constantTimeEquals(a: ByteArray, b: ByteArray): Boolean =
    MessageDigest.isEqual(a, b)

internal fun transcriptHash(
    domain: String,
    hostIdentity: PublicKey,
    hostEphemeral: PublicKey,
    companionIdentity: PublicKey,
    companionEphemeral: PublicKey,
    deviceName: String? = null,
): ByteArray {
    val out = ArrayList<Byte>()
    out.addAll(domain.toByteArray(Charsets.UTF_8).toList())
    out.addAll(hostIdentity.bytes.toList())
    out.addAll(hostEphemeral.bytes.toList())
    out.addAll(companionIdentity.bytes.toList())
    out.addAll(companionEphemeral.bytes.toList())
    (deviceName ?: "").toByteArray(Charsets.UTF_8).let { out.addAll(it.toList()) }
    return sha256(out.toByteArray())
}

internal fun tokenProof(
    token: ByteArray,
    role: Role,
    identity: PublicKey,
    ephemeral: PublicKey,
): ByteArray {
    val msg = TOKEN_PROOF_DOMAIN.toByteArray(Charsets.UTF_8) +
        byteArrayOf(role.code.toByte()) +
        identity.bytes +
        ephemeral.bytes
    return hmacSha256(token, msg)
}

internal fun verifyTokenProof(
    token: ByteArray,
    role: Role,
    identity: PublicKey,
    ephemeral: PublicKey,
    proof: ByteArray,
): Boolean = constantTimeEquals(tokenProof(token, role, identity, ephemeral), proof)

internal fun confirmMac(
    staticShared: ByteArray,
    transcript: ByteArray,
    role: Role,
    sasConfirmed: Boolean,
): ByteArray {
    val msg = CONFIRM_DOMAIN.toByteArray(Charsets.UTF_8) +
        transcript +
        byteArrayOf(role.code.toByte(), if (sasConfirmed) 1 else 0)
    return hmacSha256(staticShared, msg)
}

internal fun verifyConfirmMac(
    staticShared: ByteArray,
    transcript: ByteArray,
    role: Role,
    sasConfirmed: Boolean,
    mac: ByteArray,
): Boolean = constantTimeEquals(confirmMac(staticShared, transcript, role, sasConfirmed), mac)

class PairingPayload(
    val version: Int,
    val address: String,
    val port: Int,
    token: ByteArray,
    val issuedAt: Long,
    val expiresAt: Long,
    val hostPublicKey: PublicKey,
) {
    val token: ByteArray = token.copyOf()

    fun validateStructure() {
        if (version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: $version")
        }
        if (address.isEmpty()) {
            throw ProtocolException("invalid pairing payload: empty host address")
        }
        if (port !in 1..0xFFFF) {
            throw ProtocolException("invalid pairing payload: port must not be zero")
        }
        if (token.size != PAIRING_TOKEN_LEN) {
            throw ProtocolException("invalid pairing payload: token must be 16 bytes")
        }
        if (issuedAt < 0 || expiresAt < 0) {
            throw ProtocolException("invalid pairing payload: timestamp must be non-negative")
        }
        if (expiresAt <= issuedAt) {
            throw ProtocolException("invalid pairing payload: expiry must be after issue time")
        }
        if (expiresAt - issuedAt > MAX_PAIRING_TTL_SECS) {
            throw ProtocolException("invalid pairing payload: pairing token TTL is too long")
        }
    }

    fun isExpired(nowUnix: Long): Boolean = nowUnix >= expiresAt

    fun validate(nowUnix: Long) {
        validateStructure()
        if (isExpired(nowUnix)) {
            throw ProtocolException("pairing payload expired")
        }
    }

    fun endpoint(): Endpoint = Endpoint(address, port)

    fun encode(): String {
        validateStructure()
        val obj = buildJsonObject {
            put("version", version)
            put("address", address)
            put("port", port)
            put("token", b64UrlEncode(token))
            put("issued_at", issuedAt)
            put("expires_at", expiresAt)
            put("host_public_key", b64UrlEncode(hostPublicKey.bytes))
        }
        return protocolJson.encodeToString(JsonObject.serializer(), obj)
    }

    override fun equals(other: Any?): Boolean =
        other is PairingPayload &&
            version == other.version &&
            address == other.address &&
            port == other.port &&
            token.contentEquals(other.token) &&
            issuedAt == other.issuedAt &&
            expiresAt == other.expiresAt &&
            hostPublicKey == other.hostPublicKey

    override fun hashCode(): Int {
        var result = version
        result = 31 * result + address.hashCode()
        result = 31 * result + port
        result = 31 * result + token.contentHashCode()
        result = 31 * result + issuedAt.hashCode()
        result = 31 * result + expiresAt.hashCode()
        result = 31 * result + hostPublicKey.hashCode()
        return result
    }

    companion object {
        fun generate(
            address: String,
            port: Int,
            hostPublicKey: PublicKey,
            nowUnix: Long,
        ): PairingPayload {
            val token = ByteArray(PAIRING_TOKEN_LEN)
            SecureRandom().nextBytes(token)
            return withToken(address, port, hostPublicKey, token, nowUnix, DEFAULT_PAIRING_TTL_SECS)
        }

        fun withToken(
            address: String,
            port: Int,
            hostPublicKey: PublicKey,
            token: ByteArray,
            issuedAt: Long,
            ttlSecs: Long,
        ): PairingPayload {
            if (ttlSecs !in 1..MAX_PAIRING_TTL_SECS) {
                throw ProtocolException(
                    "invalid pairing payload: TTL must be between 1 and $MAX_PAIRING_TTL_SECS seconds",
                )
            }
            val expiresAt = try {
                Math.addExact(issuedAt, ttlSecs)
            } catch (e: ArithmeticException) {
                throw ProtocolException("invalid pairing payload: expiry overflow", e)
            }
            val payload = PairingPayload(
                PROTOCOL_VERSION,
                address,
                port,
                token,
                issuedAt,
                expiresAt,
                hostPublicKey,
            )
            payload.validateStructure()
            return payload
        }

        fun decode(encoded: String): PairingPayload {
            val context = "invalid pairing payload"
            val obj = parseJsonObject(encoded, context)
            val version = obj.requireInt("version", context)
            val address = obj.requireString("address", context)
            val port = obj.requireLong("port", context).let {
                if (it !in 0..0xFFFF) throw ProtocolException("$context: invalid port")
                it.toInt()
            }
            val token = try {
                b64UrlDecode(obj.requireString("token", context))
            } catch (e: ProtocolException) {
                throw ProtocolException("$context: invalid token", e)
            }
            if (token.size != PAIRING_TOKEN_LEN) {
                throw ProtocolException("$context: invalid token length")
            }
            val issuedAt = obj.requireLong("issued_at", context)
            val expiresAt = obj.requireLong("expires_at", context)
            val hostPublicKey = obj.requirePublicKey("host_public_key", context)
            if (issuedAt < 0 || expiresAt < 0) {
                throw ProtocolException("$context: timestamp must be non-negative")
            }
            val payload = PairingPayload(
                version,
                address,
                port,
                token,
                issuedAt,
                expiresAt,
                hostPublicKey,
            )
            payload.validateStructure()
            return payload
        }
    }
}

private fun ByteArray?.contentEqualsNullable(other: ByteArray?): Boolean =
    if (this == null || other == null) this == null && other == null else contentEquals(other)

sealed class PairingMessage {
    abstract val version: Int
    abstract val role: Role

    class Hello(
        override val version: Int,
        override val role: Role,
        val identityPublicKey: PublicKey,
        val ephemeralPublicKey: PublicKey,
        tokenProof: ByteArray?,
        val deviceName: String? = null,
    ) : PairingMessage() {
        val tokenProof: ByteArray? = tokenProof?.copyOf()

        override fun equals(other: Any?): Boolean =
            other is Hello &&
                version == other.version &&
                role == other.role &&
                identityPublicKey == other.identityPublicKey &&
                ephemeralPublicKey == other.ephemeralPublicKey &&
                tokenProof.contentEqualsNullable(other.tokenProof) &&
                deviceName == other.deviceName

        override fun hashCode(): Int {
            var result = version
            result = 31 * result + role.hashCode()
            result = 31 * result + identityPublicKey.hashCode()
            result = 31 * result + ephemeralPublicKey.hashCode()
            result = 31 * result + (tokenProof?.contentHashCode() ?: 0)
            result = 31 * result + (deviceName?.hashCode() ?: 0)
            return result
        }
    }

    class Response(
        override val version: Int,
        override val role: Role,
        val identityPublicKey: PublicKey,
        val ephemeralPublicKey: PublicKey,
        tokenProof: ByteArray?,
    ) : PairingMessage() {
        val tokenProof: ByteArray? = tokenProof?.copyOf()

        override fun equals(other: Any?): Boolean =
            other is Response &&
                version == other.version &&
                role == other.role &&
                identityPublicKey == other.identityPublicKey &&
                ephemeralPublicKey == other.ephemeralPublicKey &&
                tokenProof.contentEqualsNullable(other.tokenProof)

        override fun hashCode(): Int {
            var result = version
            result = 31 * result + role.hashCode()
            result = 31 * result + identityPublicKey.hashCode()
            result = 31 * result + ephemeralPublicKey.hashCode()
            result = 31 * result + (tokenProof?.contentHashCode() ?: 0)
            return result
        }
    }

    class Confirm(
        override val version: Int,
        override val role: Role,
        val sasConfirmed: Boolean,
        confirmMac: ByteArray,
    ) : PairingMessage() {
        val confirmMac: ByteArray = confirmMac.copyOf()

        override fun equals(other: Any?): Boolean =
            other is Confirm &&
                version == other.version &&
                role == other.role &&
                sasConfirmed == other.sasConfirmed &&
                confirmMac.contentEquals(other.confirmMac)

        override fun hashCode(): Int {
            var result = version
            result = 31 * result + role.hashCode()
            result = 31 * result + sasConfirmed.hashCode()
            result = 31 * result + confirmMac.contentHashCode()
            return result
        }
    }
}

fun encodePairingMessage(message: PairingMessage): ByteArray {
    val obj = when (message) {
        is PairingMessage.Hello -> buildJsonObject {
            put("type", "hello")
            put("version", message.version)
            put("role", message.role.jsonName)
            put("identity_public_key", b64UrlEncode(message.identityPublicKey.bytes))
            put("ephemeral_public_key", b64UrlEncode(message.ephemeralPublicKey.bytes))
            message.tokenProof?.let { put("token_proof", b64UrlEncode(it)) }
            message.deviceName?.let { put("device_name", it) }
        }
        is PairingMessage.Response -> buildJsonObject {
            put("type", "response")
            put("version", message.version)
            put("role", message.role.jsonName)
            put("identity_public_key", b64UrlEncode(message.identityPublicKey.bytes))
            put("ephemeral_public_key", b64UrlEncode(message.ephemeralPublicKey.bytes))
            message.tokenProof?.let { put("token_proof", b64UrlEncode(it)) }
        }
        is PairingMessage.Confirm -> buildJsonObject {
            put("type", "confirm")
            put("version", message.version)
            put("role", message.role.jsonName)
            put("sas_confirmed", message.sasConfirmed)
            put("confirm_mac", b64UrlEncode(message.confirmMac))
        }
    }
    return protocolJson.encodeToString(JsonObject.serializer(), obj).toByteArray(Charsets.UTF_8)
}

fun decodePairingMessage(bytes: ByteArray): PairingMessage {
    val context = "serialization failed"
    val obj = parseJsonObject(bytes, context)
    val type = obj.requireString("type", context)
    val version = obj.requireInt("version", context)
    val role = Role.fromJsonName(obj.requireString("role", context))
    return when (type) {
        "hello" -> PairingMessage.Hello(
            version,
            role,
            obj.requirePublicKey("identity_public_key", context),
            obj.requirePublicKey("ephemeral_public_key", context),
            obj.optionalBytes32("token_proof", context),
            obj.optionalString("device_name", context),
        )
        "response" -> PairingMessage.Response(
            version,
            role,
            obj.requirePublicKey("identity_public_key", context),
            obj.requirePublicKey("ephemeral_public_key", context),
            obj.optionalBytes32("token_proof", context),
        )
        "confirm" -> PairingMessage.Confirm(
            version,
            role,
            obj.requireBool("sas_confirmed", context),
            obj.requireBytes32("confirm_mac", context),
        )
        else -> throw ProtocolException("$context: unknown pairing message type: $type")
    }
}

class PairingHost(
    private val identity: KeyPair,
    val payload: PairingPayload?,
    private val ephemeral: KeyPair = KeyPair.generate(),
) {
    constructor(identity: KeyPair, ephemeral: KeyPair = KeyPair.generate()) :
        this(identity, null, ephemeral)

    private var peerIdentity: PublicKey? = null
    private var staticShared: ByteArray? = null
    private var sessionKeysValue: SessionKeys? = null
    private var transcript: ByteArray? = null
    private var fingerprintValue: Fingerprint? = null
    private var pairedAt: Long = 0
    private var localConfirmed: Boolean = false
    private var peerConfirmed: Boolean = false

    init {
        payload?.let {
            it.validateStructure()
            if (it.hostPublicKey != identity.public) {
                throw ProtocolException("host public key does not match pairing payload")
            }
        }
    }

    fun handleHello(hello: PairingMessage.Hello, nowUnix: Long): PairingMessage.Response {
        if (peerIdentity != null) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (hello.version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: ${hello.version}")
        }
        if (hello.role != Role.COMPANION) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        val payload = payload
        if (payload != null) {
            payload.validate(nowUnix)
            val proof = hello.tokenProof
                ?: throw ProtocolException("pairing token proof invalid")
            if (!verifyTokenProof(
                    payload.token,
                    Role.COMPANION,
                    hello.identityPublicKey,
                    hello.ephemeralPublicKey,
                    proof,
                )
            ) {
                throw ProtocolException("pairing token proof invalid")
            }
        } else if (hello.tokenProof != null) {
            throw ProtocolException("unexpected message for current handshake state")
        }

        val ephemeralShared = computeSharedSecret(ephemeral.privateBytes(), hello.ephemeralPublicKey)
        val keys = SessionKeys.derive(ephemeralShared)
        val static = computeSharedSecret(identity.privateBytes(), hello.identityPublicKey)
        val hostPublic = identity.public
        val hostEphemeral = ephemeral.public
        val tx = transcriptHash(
            PAIRING_TRANSCRIPT_DOMAIN,
            hostPublic,
            hostEphemeral,
            hello.identityPublicKey,
            hello.ephemeralPublicKey,
            hello.deviceName,
        )
        val proof = payload?.let { tokenProof(it.token, Role.HOST, hostPublic, hostEphemeral) }

        peerIdentity = hello.identityPublicKey
        staticShared = static
        sessionKeysValue = keys
        transcript = tx
        fingerprintValue = computeCombinedFingerprint(hostPublic, hello.identityPublicKey)
        pairedAt = nowUnix

        return PairingMessage.Response(
            PROTOCOL_VERSION,
            Role.HOST,
            hostPublic,
            hostEphemeral,
            proof,
        )
    }

    fun fingerprint(): Fingerprint =
        fingerprintValue ?: throw ProtocolException("handshake is not complete")

    fun sas(): String = fingerprintToSasString(fingerprint())

    fun sasDigits(): String = fingerprintToSasDigits(fingerprint())

    fun confirmSas(): PairingMessage.Confirm {
        val tx = transcript ?: throw ProtocolException("handshake is not complete")
        val shared = staticShared ?: throw ProtocolException("handshake is not complete")
        if (localConfirmed) throw ProtocolException("unexpected message for current handshake state")
        val mac = confirmMac(shared, tx, Role.HOST, true)
        localConfirmed = true
        return PairingMessage.Confirm(PROTOCOL_VERSION, Role.HOST, true, mac)
    }

    fun handleConfirm(confirm: PairingMessage.Confirm) {
        val tx = transcript ?: throw ProtocolException("handshake is not complete")
        val shared = staticShared ?: throw ProtocolException("handshake is not complete")
        if (peerConfirmed) throw ProtocolException("unexpected message for current handshake state")
        if (confirm.version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: ${confirm.version}")
        }
        if (confirm.role != Role.COMPANION) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (!confirm.sasConfirmed) throw ProtocolException("SAS was not confirmed")
        if (!verifyConfirmMac(shared, tx, Role.COMPANION, true, confirm.confirmMac)) {
            throw ProtocolException("key confirmation failed")
        }
        peerConfirmed = true
    }

    fun isComplete(): Boolean = localConfirmed && peerConfirmed

    fun trustedPeer(): TrustedPeer? {
        if (!isComplete()) return null
        val peer = peerIdentity ?: return null
        return TrustedPeer(peer, "", null, pairedAt)
    }

    fun sessionKeys(): SessionKeys {
        if (!isComplete()) throw ProtocolException("handshake is not complete")
        return sessionKeysValue ?: throw ProtocolException("handshake is not complete")
    }
}

class PairingCompanion(
    private val identity: KeyPair,
    val payload: PairingPayload?,
    nowUnix: Long,
    private val ephemeral: KeyPair = KeyPair.generate(),
    private val deviceName: String? = null,
) {
    companion object {
        fun forUsb(
            identity: KeyPair,
            nowUnix: Long,
            ephemeral: KeyPair = KeyPair.generate(),
            deviceName: String? = null,
        ): PairingCompanion =
            PairingCompanion(identity, null, nowUnix, ephemeral, deviceName)
    }

    private var hostIdentity: PublicKey? = payload?.hostPublicKey
    private var hostEphemeral: PublicKey? = null
    private var staticShared: ByteArray? = null
    private var sessionKeysValue: SessionKeys? = null
    private var transcript: ByteArray? = null
    private var fingerprintValue: Fingerprint? = null
    private val pairedAt: Long = nowUnix
    private var localConfirmed: Boolean = false
    private var peerConfirmed: Boolean = false

    init {
        payload?.validate(nowUnix)
    }

    fun hostIdentityValue(): PublicKey? = hostIdentity

    fun hello(): PairingMessage.Hello {
        val identityPublic = identity.public
        val ephemeralPublic = ephemeral.public
        return PairingMessage.Hello(
            PROTOCOL_VERSION,
            Role.COMPANION,
            identityPublic,
            ephemeralPublic,
            payload?.let {
                tokenProof(it.token, Role.COMPANION, identityPublic, ephemeralPublic)
            },
            deviceName,
        )
    }

    fun handleResponse(response: PairingMessage.Response) {
        if (hostEphemeral != null) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (response.version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: ${response.version}")
        }
        if (response.role != Role.HOST) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        val payload = payload
        if (payload != null) {
            if (response.identityPublicKey != payload.hostPublicKey) {
                throw ProtocolException("host public key does not match pairing payload")
            }
            val proof = response.tokenProof
                ?: throw ProtocolException("pairing token proof invalid")
            if (!verifyTokenProof(
                    payload.token,
                    Role.HOST,
                    response.identityPublicKey,
                    response.ephemeralPublicKey,
                    proof,
                )
            ) {
                throw ProtocolException("pairing token proof invalid")
            }
        } else if (response.tokenProof != null) {
            throw ProtocolException("unexpected message for current handshake state")
        }

        val ephemeralShared = computeSharedSecret(ephemeral.privateBytes(), response.ephemeralPublicKey)
        val keys = SessionKeys.derive(ephemeralShared)
        val static = computeSharedSecret(identity.privateBytes(), response.identityPublicKey)
        val companionPublic = identity.public
        val companionEphemeral = ephemeral.public
        val tx = transcriptHash(
            PAIRING_TRANSCRIPT_DOMAIN,
            response.identityPublicKey,
            response.ephemeralPublicKey,
            companionPublic,
            companionEphemeral,
            deviceName,
        )
        hostIdentity = response.identityPublicKey
        hostEphemeral = response.ephemeralPublicKey
        staticShared = static
        sessionKeysValue = keys
        transcript = tx
        fingerprintValue = computeCombinedFingerprint(response.identityPublicKey, companionPublic)
    }

    fun fingerprint(): Fingerprint =
        fingerprintValue ?: throw ProtocolException("handshake is not complete")

    fun sas(): String = fingerprintToSasString(fingerprint())

    fun sasDigits(): String = fingerprintToSasDigits(fingerprint())

    fun confirmSas(): PairingMessage.Confirm {
        val tx = transcript ?: throw ProtocolException("handshake is not complete")
        val shared = staticShared ?: throw ProtocolException("handshake is not complete")
        if (localConfirmed) throw ProtocolException("unexpected message for current handshake state")
        val mac = confirmMac(shared, tx, Role.COMPANION, true)
        localConfirmed = true
        return PairingMessage.Confirm(PROTOCOL_VERSION, Role.COMPANION, true, mac)
    }

    fun handleConfirm(confirm: PairingMessage.Confirm) {
        val tx = transcript ?: throw ProtocolException("handshake is not complete")
        val shared = staticShared ?: throw ProtocolException("handshake is not complete")
        if (peerConfirmed) throw ProtocolException("unexpected message for current handshake state")
        if (confirm.version != PROTOCOL_VERSION) {
            throw ProtocolException("unsupported protocol version: ${confirm.version}")
        }
        if (confirm.role != Role.HOST) {
            throw ProtocolException("unexpected message for current handshake state")
        }
        if (!confirm.sasConfirmed) throw ProtocolException("SAS was not confirmed")
        if (!verifyConfirmMac(shared, tx, Role.HOST, true, confirm.confirmMac)) {
            throw ProtocolException("key confirmation failed")
        }
        peerConfirmed = true
    }

    fun isComplete(): Boolean = localConfirmed && peerConfirmed

    fun trustedPeer(): TrustedPeer? {
        if (!isComplete()) return null
        val hostIdentity = hostIdentity ?: return null
        return TrustedPeer(hostIdentity, "", payload?.endpoint(), pairedAt)
    }

    fun sessionKeys(): SessionKeys {
        if (!isComplete()) throw ProtocolException("handshake is not complete")
        return sessionKeysValue ?: throw ProtocolException("handshake is not complete")
    }
}
