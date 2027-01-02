package com.openmirror.protocol

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

private fun JsonObject.str(key: String): String = this[key]!!.jsonPrimitive.content
private fun JsonObject.long(key: String): Long = this[key]!!.jsonPrimitive.longOrNull!!
private fun JsonObject.int(key: String): Int = long(key).toInt()
private fun JsonObject.bool(key: String): Boolean = this[key]!!.jsonPrimitive.booleanOrNull!!
private fun JsonObject.obj(key: String): JsonObject = this[key]!!.jsonObject
private fun JsonObject.arr(key: String): JsonArray = this[key]!!.jsonArray

private fun <T> expectFailure(block: () -> T) {
    try {
        block()
        fail("expected ProtocolException")
    } catch (_: ProtocolException) {
        // expected
    }
}

class ProtocolFixturesTest {
    private val fixture = Fixtures.loadJson("protocol-fixtures.json")

    private fun keyPair(field: String): KeyPair =
        KeyPair.fromPrivateBytes(Fixtures.hexToBytes(field))

    private fun expectedControls(): Map<String, ControlEvent> = mapOf(
        "touch_down" to ControlEvent.Touch(TouchEvent(0, TouchAction.DOWN, 0.5f, 0.25f)),
        "touch_up" to ControlEvent.Touch(TouchEvent(7, TouchAction.UP, 0.0f, 1.0f)),
        "touch_move" to ControlEvent.Touch(TouchEvent(2, TouchAction.MOVE, 0.125f, 0.75f)),
        "touch_cancel" to ControlEvent.Touch(TouchEvent(-1, TouchAction.CANCEL, 0.25f, 0.5f)),
        "key_down_none" to ControlEvent.Key(KeyEvent(66, KeyAction.DOWN, null, 0)),
        "key_up_char_ascii" to ControlEvent.Key(KeyEvent(29, KeyAction.UP, "A", 1)),
        "key_down_char_eacute" to ControlEvent.Key(KeyEvent(31, KeyAction.DOWN, "é", 0)),
        "key_down_char_emoji" to ControlEvent.Key(KeyEvent(32, KeyAction.DOWN, "😀", 2)),
        "scroll" to ControlEvent.Scroll(ScrollEvent(0.25f, 0.5f, -0.75f, 1.0f)),
        "nav_home" to ControlEvent.Nav(NavAction.HOME),
        "nav_back" to ControlEvent.Nav(NavAction.BACK),
        "nav_recents" to ControlEvent.Nav(NavAction.RECENTS),
        "nav_notifications" to ControlEvent.Nav(NavAction.NOTIFICATIONS),
        "nav_quick_settings" to ControlEvent.Nav(NavAction.QUICK_SETTINGS),
        "nav_lock" to ControlEvent.Nav(NavAction.LOCK),
        "rotate_270" to ControlEvent.Rotate(270),
        "volume_up" to ControlEvent.VolumeUp,
        "volume_down" to ControlEvent.VolumeDown,
    )

    @Test
    fun constantsRolesDirectionsAndWordlistMatchRustFixture() {
        assertEquals(1, fixture.int("protocol_version"))
        assertEquals(MAX_FRAME_SIZE, fixture.int("max_frame_size"))
        assertEquals(DEFAULT_PAIRING_TTL_SECS, fixture.long("default_pairing_ttl_secs"))
        assertEquals(MAX_PAIRING_TTL_SECS, fixture.long("max_pairing_ttl_secs"))
        assertEquals(0, fixture.obj("roles").int("host"))
        assertEquals(1, fixture.obj("roles").int("companion"))
        assertEquals(1, fixture.obj("directions").int("host_to_companion"))
        assertEquals(2, fixture.obj("directions").int("companion_to_host"))
        assertEquals(0, Role.HOST.code)
        assertEquals(1, Role.COMPANION.code)
        assertEquals("host", Role.HOST.jsonName)
        assertEquals("companion", Role.COMPANION.jsonName)
        assertEquals(1, Direction.HOST_TO_COMPANION.streamId)
        assertEquals(2, Direction.COMPANION_TO_HOST.streamId)
        assertEquals(
            fixture.arr("sas_wordlist").map { it.jsonPrimitive.content },
            SAS_WORDLIST,
        )
    }

    @Test
    fun pairingPayloadAndHandshakeMatchRustFixture() {
        val pp = fixture.obj("pairing_payload")
        val hostId = keyPair(pp.str("host_identity_private_hex"))
        assertEquals(pp.str("host_public_key_hex"), Fixtures.bytesToHex(hostId.public.bytes))
        val payload = PairingPayload.decode(pp.str("json"))
        assertEquals(pp.str("json"), payload.encode())
        assertEquals(1, payload.version)
        assertEquals(pp.str("address"), payload.address)
        assertEquals(pp.int("port"), payload.port)
        assertEquals(pp.long("issued_at"), payload.issuedAt)
        assertEquals(pp.long("expires_at"), payload.expiresAt)
        assertEquals(pp.str("token_hex"), Fixtures.bytesToHex(payload.token))
        assertEquals(pp.str("host_public_key_hex"), Fixtures.bytesToHex(payload.hostPublicKey.bytes))
        assertArrayEquals(hostId.public.bytes, payload.hostPublicKey.bytes)
        assertEquals(
            pp.str("json_base64url_host_key"),
            Fixtures.b64UrlEncode(payload.hostPublicKey.bytes),
        )
        payload.validate(pp.long("issued_at"))
        assertFalse(payload.isExpired(pp.long("expires_at") - 1))
        assertTrue(payload.isExpired(pp.long("expires_at")))
        expectFailure { payload.validate(pp.long("expires_at")) }

        val p = fixture.obj("pairing")
        val companionId = keyPair(p.str("companion_identity_private_hex"))
        val hostEph = keyPair(p.str("host_ephemeral_private_hex"))
        val companionEph = keyPair(p.str("companion_ephemeral_private_hex"))
        assertEquals(p.str("host_ephemeral_public_key_hex"), Fixtures.bytesToHex(hostEph.public.bytes))
        assertEquals(
            p.str("companion_ephemeral_public_key_hex"),
            Fixtures.bytesToHex(companionEph.public.bytes),
        )
        val now = p.long("now_unix")
        val host = PairingHost(hostId, payload, hostEph)
        val companion = PairingCompanion(companionId, payload, now, companionEph)

        val hello = companion.hello()
        assertEquals(
            p.str("hello_json"),
            String(encodePairingMessage(hello), Charsets.UTF_8),
        )
        assertEquals(p.str("token_proof_companion_hex"), Fixtures.bytesToHex(hello.tokenProof!!))
        val decodedHello = decodePairingMessage(p.str("hello_json").toByteArray()) as PairingMessage.Hello
        assertEquals(hello, decodedHello)

        val response = host.handleHello(decodedHello, now)
        assertEquals(
            p.str("response_json"),
            String(encodePairingMessage(response), Charsets.UTF_8),
        )
        assertEquals(p.str("token_proof_host_hex"), Fixtures.bytesToHex(response.tokenProof!!))
        companion.handleResponse(response)

        assertEquals(p.str("fingerprint_hex"), Fixtures.bytesToHex(host.fingerprint().bytes))
        assertEquals(p.str("sas_words"), host.sas())
        assertEquals(p.str("sas_digits"), host.sasDigits())
        assertEquals(host.sas(), companion.sas())
        assertEquals(host.sasDigits(), companion.sasDigits())
        assertNull(host.trustedPeer())
        assertNull(companion.trustedPeer())
        expectFailure { host.sessionKeys() }

        val companionConfirm = companion.confirmSas()
        assertEquals(
            p.str("confirm_mac_companion_hex"),
            Fixtures.bytesToHex(companionConfirm.confirmMac),
        )
        assertEquals(
            p.str("confirm_companion_json"),
            String(encodePairingMessage(companionConfirm), Charsets.UTF_8),
        )
        host.handleConfirm(companionConfirm)
        assertNull(host.trustedPeer())
        val hostConfirm = host.confirmSas()
        assertEquals(p.str("confirm_mac_host_hex"), Fixtures.bytesToHex(hostConfirm.confirmMac))
        assertEquals(
            p.str("confirm_host_json"),
            String(encodePairingMessage(hostConfirm), Charsets.UTF_8),
        )
        companion.handleConfirm(hostConfirm)
        assertTrue(host.isComplete())
        assertTrue(companion.isComplete())

        val hostPeer = host.trustedPeer()!!
        val hostPeerFixture = p.obj("host_trusted_peer")
        assertEquals(hostPeerFixture.str("public_key_hex"), Fixtures.bytesToHex(hostPeer.publicKey.bytes))
        assertEquals(hostPeerFixture.str("name"), hostPeer.name)
        assertNull(hostPeer.endpoint)
        assertEquals(hostPeerFixture.long("paired_at"), hostPeer.pairedAt)

        val companionPeer = companion.trustedPeer()!!
        val companionPeerFixture = p.obj("companion_trusted_peer")
        assertEquals(
            companionPeerFixture.str("public_key_hex"),
            Fixtures.bytesToHex(companionPeer.publicKey.bytes),
        )
        val ep = companionPeerFixture.obj("endpoint")
        assertEquals(Endpoint(ep.str("address"), ep.int("port")), companionPeer.endpoint)
        assertEquals(companionPeerFixture.long("paired_at"), companionPeer.pairedAt)

        val hostKeys = host.sessionKeys()
        assertEquals(p.str("d2s_key_hex"), Fixtures.bytesToHex(hostKeys.companionToHost.bytes))
        assertEquals(p.str("s2d_key_hex"), Fixtures.bytesToHex(hostKeys.hostToCompanion.bytes))
        assertArrayEquals(hostKeys.companionToHost.bytes, companion.sessionKeys().companionToHost.bytes)
        assertArrayEquals(hostKeys.hostToCompanion.bytes, companion.sessionKeys().hostToCompanion.bytes)
    }

    @Test
    fun pairingFixtureRejectsTamperExpiryAndFailedFlowsPinNoTrust() {
        val pp = fixture.obj("pairing_payload")
        val p = fixture.obj("pairing")
        val hostId = keyPair(pp.str("host_identity_private_hex"))
        val companionId = keyPair(p.str("companion_identity_private_hex"))
        val payload = PairingPayload.decode(pp.str("json"))
        val now = p.long("now_unix")

        expectFailure { PairingCompanion(companionId, payload, payload.expiresAt) }
        val host = PairingHost(hostId, payload)
        val companion = PairingCompanion(companionId, payload, now)
        val hello = companion.hello()
        expectFailure { host.handleHello(hello, payload.expiresAt) }
        assertNull(host.trustedPeer())

        val badProof = hello.tokenProof!!.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() }
        val badHello = PairingMessage.Hello(
            hello.version,
            hello.role,
            hello.identityPublicKey,
            hello.ephemeralPublicKey,
            badProof,
            hello.deviceName,
        )
        expectFailure { host.handleHello(badHello, now) }
        val store = InMemoryTrustStore()
        assertTrue(store.list().isEmpty())
        assertNull(host.trustedPeer())
        assertNull(companion.trustedPeer())

        val response = host.handleHello(hello, now)
        companion.handleResponse(response)
        val confirm = companion.confirmSas()
        val badConfirm = PairingMessage.Confirm(
            confirm.version,
            confirm.role,
            confirm.sasConfirmed,
            confirm.confirmMac.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() },
        )
        expectFailure { host.handleConfirm(badConfirm) }
        assertFalse(host.isComplete())
        assertNull(host.trustedPeer())
    }

    @Test
    fun deviceNameIsBoundToConfirmMacInPairingAndReconnect() {
        val pp = fixture.obj("pairing_payload")
        val p = fixture.obj("pairing")
        val s = fixture.obj("session")
        val d = fixture.obj("device_name_binding")
        val name = d.str("device_name")
        val hostId = keyPair(pp.str("host_identity_private_hex"))
        val companionId = keyPair(p.str("companion_identity_private_hex"))
        val payload = PairingPayload.decode(pp.str("json"))
        val now = p.long("now_unix")

        val pairingCompanion = PairingCompanion(
            companionId,
            payload,
            now,
            keyPair(p.str("companion_ephemeral_private_hex")),
            name,
        )
        val pairingHost = PairingHost(
            hostId,
            payload,
            keyPair(p.str("host_ephemeral_private_hex")),
        )
        val pairingHello = pairingCompanion.hello()
        assertEquals(
            d.str("pairing_hello_json"),
            String(encodePairingMessage(pairingHello), Charsets.UTF_8),
        )
        val pairingResponse = pairingHost.handleHello(pairingHello, now)
        pairingCompanion.handleResponse(pairingResponse)
        val companionConfirm = pairingCompanion.confirmSas()
        assertEquals(
            d.str("pairing_confirm_mac_companion_hex"),
            Fixtures.bytesToHex(companionConfirm.confirmMac),
        )
        pairingHost.handleConfirm(companionConfirm)
        val hostConfirm = pairingHost.confirmSas()
        assertEquals(
            d.str("pairing_confirm_mac_host_hex"),
            Fixtures.bytesToHex(hostConfirm.confirmMac),
        )
        pairingCompanion.handleConfirm(hostConfirm)
        assertTrue(pairingHost.isComplete())
        assertTrue(pairingCompanion.isComplete())

        // Changing the name in transit fails confirm MAC verification.
        val tamperedCompanion = PairingCompanion(
            companionId,
            payload,
            now,
            keyPair(p.str("companion_ephemeral_private_hex")),
            name,
        )
        val tamperedPairingHello = tamperedCompanion.hello().let {
            PairingMessage.Hello(
                it.version,
                it.role,
                it.identityPublicKey,
                it.ephemeralPublicKey,
                it.tokenProof,
                "Spoofed Phone",
            )
        }
        val tamperedHost = PairingHost(
            hostId,
            payload,
            keyPair(p.str("host_ephemeral_private_hex")),
        )
        tamperedCompanion.handleResponse(tamperedHost.handleHello(tamperedPairingHello, now))
        expectFailure { tamperedHost.handleConfirm(tamperedCompanion.confirmSas()) }
        assertFalse(tamperedHost.isComplete())
        assertNull(tamperedHost.trustedPeer())

        val hostStore = InMemoryTrustStore().apply {
            add(TrustedPeer(companionId.public, name, null, now))
        }
        val initiator = SessionInitiator(
            companionId,
            Role.COMPANION,
            hostId.public,
            keyPair(s.str("companion_ephemeral_private_hex")),
            name,
        )
        val responder = SessionResponder(
            hostId,
            Role.HOST,
            keyPair(s.str("host_ephemeral_private_hex")),
        )
        val sessionHello = initiator.hello()
        assertEquals(
            d.str("session_hello_json"),
            String(encodeSessionHandshake(sessionHello), Charsets.UTF_8),
        )
        initiator.handleResponse(responder.handleHello(sessionHello, hostStore))
        val initiatorConfirm = initiator.confirm()
        assertEquals(
            d.str("session_confirm_mac_companion_hex"),
            Fixtures.bytesToHex(initiatorConfirm.keyConfirmation),
        )
        responder.handleConfirm(initiatorConfirm)
        val responderConfirm = responder.confirm()
        assertEquals(
            d.str("session_confirm_mac_host_hex"),
            Fixtures.bytesToHex(responderConfirm.keyConfirmation),
        )
        initiator.handleConfirm(responderConfirm)
        assertTrue(initiator.isComplete())
        assertTrue(responder.isComplete())

        val tamperedInitiator = SessionInitiator(
            companionId,
            Role.COMPANION,
            hostId.public,
            deviceName = name,
        )
        val tamperedSessionHello = tamperedInitiator.hello().let {
            SessionHandshakeMessage.Hello(
                it.version,
                it.role,
                it.identityPublicKey,
                it.ephemeralPublicKey,
                "Spoofed Phone",
            )
        }
        val tamperedResponder = SessionResponder(hostId, Role.HOST)
        tamperedInitiator.handleResponse(tamperedResponder.handleHello(tamperedSessionHello, hostStore))
        tamperedResponder.confirm()
        expectFailure { tamperedResponder.handleConfirm(tamperedInitiator.confirm()) }
        assertFalse(tamperedResponder.isComplete())
    }

    @Test
    fun deterministicSessionReconnectAndEncryptedEnvelopesMatchRustFixture() {
        val p = fixture.obj("pairing")
        val s = fixture.obj("session")
        val hostId = keyPair(p.str("host_identity_private_hex"))
        val companionId = keyPair(p.str("companion_identity_private_hex"))
        val hostSessionEph = keyPair(s.str("host_ephemeral_private_hex"))
        val companionSessionEph = keyPair(s.str("companion_ephemeral_private_hex"))
        assertEquals(
            s.str("host_ephemeral_public_key_hex"),
            Fixtures.bytesToHex(hostSessionEph.public.bytes),
        )
        assertEquals(
            s.str("companion_ephemeral_public_key_hex"),
            Fixtures.bytesToHex(companionSessionEph.public.bytes),
        )

        val hostStore = InMemoryTrustStore()
        hostStore.add(
            TrustedPeer(companionId.public, "", null, p.long("now_unix")),
        )
        val initiator = SessionInitiator(companionId, Role.COMPANION, hostId.public, companionSessionEph)
        val responder = SessionResponder(hostId, Role.HOST, hostSessionEph)

        val hello = initiator.hello()
        assertEquals(
            s.str("hello_json"),
            String(encodeSessionHandshake(hello), Charsets.UTF_8),
        )
        val decodedHello =
            decodeSessionHandshake(s.str("hello_json").toByteArray()) as SessionHandshakeMessage.Hello
        val response = responder.handleHello(decodedHello, hostStore)
        assertEquals(
            s.str("response_json"),
            String(encodeSessionHandshake(response), Charsets.UTF_8),
        )
        initiator.handleResponse(response)

        val initiatorConfirm = initiator.confirm()
        val responderConfirm = responder.confirm()
        assertEquals(
            s.str("confirm_mac_companion_hex"),
            Fixtures.bytesToHex(initiatorConfirm.keyConfirmation),
        )
        assertEquals(
            s.str("confirm_mac_host_hex"),
            Fixtures.bytesToHex(responderConfirm.keyConfirmation),
        )
        assertEquals(
            s.str("confirm_companion_json"),
            String(encodeSessionHandshake(initiatorConfirm), Charsets.UTF_8),
        )
        assertEquals(
            s.str("confirm_host_json"),
            String(encodeSessionHandshake(responderConfirm), Charsets.UTF_8),
        )
        responder.handleConfirm(initiatorConfirm)
        initiator.handleConfirm(responderConfirm)
        assertTrue(initiator.isComplete())
        assertTrue(responder.isComplete())
        assertEquals(hostStore.get(companionId.public), responder.peer())

        val hostKeys = responder.sessionKeys()
        val companionKeys = initiator.sessionKeys()
        assertEquals(s.str("d2s_key_hex"), Fixtures.bytesToHex(hostKeys.companionToHost.bytes))
        assertEquals(s.str("s2d_key_hex"), Fixtures.bytesToHex(hostKeys.hostToCompanion.bytes))
        assertEquals(s.str("companion_d2s_key_hex"), Fixtures.bytesToHex(companionKeys.companionToHost.bytes))
        assertEquals(s.str("companion_s2d_key_hex"), Fixtures.bytesToHex(companionKeys.hostToCompanion.bytes))

        val envelopes = fixture.arr("encrypted_frames")
        val hostSession = EncryptedSession(hostKeys, Role.HOST)
        val companionSession = EncryptedSession(companionKeys, Role.COMPANION)
        val sealedControl = hostSession.seal(
            Frame(FrameKind.CONTROL, encodeControl(expectedControls().getValue("touch_down"))),
        )
        assertEquals(
            envelopes[0].jsonObject.str("envelope_hex"),
            Fixtures.bytesToHex(sealedControl.payload),
        )
        val sealedHeartbeat = companionSession.seal(
            Frame(
                FrameKind.HEARTBEAT,
                Fixtures.hexToBytes(envelopes[1].jsonObject.str("plaintext_hex")),
            ),
        )
        assertEquals(
            envelopes[1].jsonObject.str("envelope_hex"),
            Fixtures.bytesToHex(sealedHeartbeat.payload),
        )
        val sealedSecond = hostSession.seal(
            Frame(
                FrameKind.HEARTBEAT,
                Fixtures.hexToBytes(envelopes[2].jsonObject.str("plaintext_hex")),
            ),
        )
        assertEquals(
            envelopes[2].jsonObject.str("envelope_hex"),
            Fixtures.bytesToHex(sealedSecond.payload),
        )
        assertEquals(
            encodeControl(expectedControls().getValue("touch_down")).toList(),
            companionSession.open(sealedControl).payload.toList(),
        )
        assertArrayEquals(
            Fixtures.hexToBytes(envelopes[1].jsonObject.str("plaintext_hex")),
            hostSession.open(sealedHeartbeat).payload,
        )

        // Envelopes never carry their plaintext payload verbatim.
        for ((index, sealed) in listOf(sealedControl, sealedHeartbeat, sealedSecond).withIndex()) {
            val plaintext = Fixtures.hexToBytes(envelopes[index].jsonObject.str("plaintext_hex"))
            assertFalse(
                "plaintext leaked into encrypted envelope ${envelopes[index].jsonObject.str("name")}",
                sealed.payload.containsSubarray(plaintext),
            )
        }

        // Replay, rollback, tamper, wrong kind, and wrong direction are rejected.
        expectFailure { companionSession.open(sealedControl) }
        val tamperedSecond = Frame(
            sealedSecond.kind,
            sealedSecond.payload.copyOf().also { it[8] = (it[8].toInt() xor 1).toByte() },
        )
        expectFailure { companionSession.open(tamperedSecond) }
        assertArrayEquals(
            Fixtures.hexToBytes(envelopes[2].jsonObject.str("plaintext_hex")),
            companionSession.open(sealedSecond).payload,
        )
        expectFailure { companionSession.open(sealedSecond) }
        expectFailure { companionSession.open(sealedControl) }

        val tampered = Frame(
            sealedControl.kind,
            sealedControl.payload.copyOf().also { it[10] = (it[10].toInt() xor 1).toByte() },
        )
        expectFailure { EncryptedSession(companionKeys, Role.COMPANION).open(tampered) }
        expectFailure {
            EncryptedSession(companionKeys, Role.COMPANION).open(
                Frame(FrameKind.VIDEO, sealedControl.payload),
            )
        }
        expectFailure {
            EncryptedSession(companionKeys, Role.COMPANION).open(sealedHeartbeat)
        }
        expectFailure {
            EncryptedSession(hostKeys, Role.HOST).open(sealedControl)
        }

        // A validly encrypted seq=0 envelope is rejected even on a fresh session.
        for (element in fixture.arr("encrypted_frame_rejections")) {
            val rejection = element.jsonObject
            val plaintext = Fixtures.hexToBytes(rejection.str("plaintext_hex"))
            val envelope = Fixtures.hexToBytes(rejection.str("envelope_hex"))
            assertFalse(
                "plaintext leaked into rejected envelope ${rejection.str("name")}",
                envelope.containsSubarray(plaintext),
            )
            val frame = Frame(FrameKind.fromCode(rejection.int("kind")), envelope)
            val (keys, role) = when (rejection.str("direction")) {
                "host_to_companion" -> companionKeys to Role.COMPANION
                "companion_to_host" -> hostKeys to Role.HOST
                else -> throw AssertionError(
                    "unknown fixture direction: ${rejection.str("direction")}",
                )
            }
            expectFailure { EncryptedSession(keys, role).open(frame) }
        }
    }

    private fun ByteArray.containsSubarray(needle: ByteArray): Boolean =
        needle.isNotEmpty() && indices.any { start ->
            start + needle.size <= size &&
                needle.indices.all { i -> this[start + i] == needle[i] }
        }

    @Test
    fun frameCodecAndControlPayloadsMatchRustFixture() {
        for (element in fixture.arr("frames")) {
            val entry = element.jsonObject
            val payload = Fixtures.hexToBytes(entry.str("payload_hex"))
            val frame = Frame(FrameKind.fromCode(entry.int("kind")), payload)
            val encoded = encodeFrame(frame)
            assertEquals(entry.str("frame_hex"), Fixtures.bytesToHex(encoded))
            val decoder = FrameDecoder()
            decoder.feed(encoded)
            assertEquals(frame, decoder.tryDecode())
            assertNull(decoder.tryDecode())
        }

        assertEquals(FrameKind.TRUST_REVOKE, FrameKind.fromCode(0x09))
        assertArrayEquals(
            byteArrayOf(TRUST_REVOKE_VERSION.toByte()),
            encodeTrustRevoke(),
        )
        decodeTrustRevoke(byteArrayOf(TRUST_REVOKE_VERSION.toByte()))
        assertEquals("01", Fixtures.bytesToHex(encodeTrustRevoke()))
        expectFailure { decodeTrustRevoke(byteArrayOf(2)) }

        val controls = expectedControls()
        val fixtureControls = fixture.arr("control_events")
        assertEquals(controls.size, fixtureControls.size)
        for (element in fixtureControls) {
            val entry = element.jsonObject
            val name = entry.str("name")
            val expected = controls.getValue(name)
            val payload = Fixtures.hexToBytes(entry.str("payload_hex"))
            assertEquals(name, entry.str("payload_hex"), Fixtures.bytesToHex(encodeControl(expected)))
            assertEquals(name, expected, decodeControl(payload))
        }
    }

    @Test
    fun videoPacketsAndCapabilityMatchRustFixture() {
        val video = fixture.obj("video")
        assertEquals(
            video.str("capability_json"),
            String(encodeVideoCapability(VideoCapability.HOST_H264_V1), Charsets.UTF_8),
        )
        val decoded = decodeVideoCapability(video.str("capability_json").toByteArray())
        assertEquals(video.int("capability_version"), decoded.version)
        assertEquals(listOf("h264"), decoded.codecs)
        assertEquals(listOf("baseline", "main"), decoded.profiles)
        assertTrue(decoded.supportsH264())
        assertEquals(FrameKind.CAPABILITY, FrameKind.fromCode(0x07))
        assertEquals(FrameKind.VIDEO_FEEDBACK, FrameKind.fromCode(0x08))

        val feedbackEntry = video.obj("feedback_packet")
        assertEquals(feedbackEntry.int("version"), VIDEO_FEEDBACK_VERSION)
        val feedback = decodeVideoFeedback(Fixtures.hexToBytes(feedbackEntry.str("packet_hex")))
        assertEquals(feedbackEntry.bool("pressure"), feedback.pressure)
        assertEquals(feedbackEntry.long("dropped_frames"), feedback.droppedFrames)
        assertEquals(feedbackEntry.long("decode_errors"), feedback.decodeErrors)
        assertEquals(
            feedbackEntry.str("packet_hex"),
            Fixtures.bytesToHex(
                encodeVideoFeedback(
                    VideoFeedback(
                        feedback.pressure,
                        feedback.droppedFrames,
                        feedback.decodeErrors,
                    ),
                ),
            ),
        )
        assertEquals(
            VideoFeedback(pressure = false, droppedFrames = 0, decodeErrors = 0),
            decodeVideoFeedback(encodeVideoFeedback(VideoFeedback.HEALTHY)),
        )

        for (field in listOf("config_packet", "keyframe_packet", "delta_packet")) {
            val entry = video.obj(field)
            val packet = decodeVideoPacket(Fixtures.hexToBytes(entry.str("packet_hex")))
            assertEquals(entry.int("version"), VIDEO_PACKET_VERSION)
            assertEquals(
                VideoPacketType.fromCode(entry.int("type")),
                packet.type,
            )
            assertEquals(entry.bool("keyframe"), packet.keyframe)
            assertEquals(entry.int("rotation"), packet.rotationQuarterTurns)
            assertEquals(entry.int("width"), packet.width)
            assertEquals(entry.int("height"), packet.height)
            assertEquals(entry.long("sequence"), packet.sequence)
            assertEquals(entry.long("timestamp_us"), packet.timestampUs)
            assertArrayEquals(Fixtures.hexToBytes(entry.str("data_hex")), packet.data)
            assertEquals(entry.str("packet_hex"), Fixtures.bytesToHex(encodeVideoPacket(packet)))
        }
    }

    @Test
    fun videoPacketRejectsInvalidEnvelope() {
        val video = fixture.obj("video")
        val valid = Fixtures.hexToBytes(video.obj("keyframe_packet").str("packet_hex"))
        expectFailure { decodeVideoPacket(valid.copyOf(10)) }
        expectFailure { decodeVideoPacket(valid.copyOf().also { it[0] = 2 }) }
        expectFailure { decodeVideoPacket(valid.copyOf().also { it[1] = 9 }) }
        expectFailure { decodeVideoPacket(valid.copyOf().also { it[2] = 2 }) }
        expectFailure { decodeVideoPacket(valid.copyOf().also { it[3] = 4 }) }
        expectFailure { decodeVideoPacket(valid.copyOf(valid.size - 1)) }
    }

    @Test
    fun videoFeedbackRejectsInvalidEnvelope() {
        val valid = Fixtures.hexToBytes("010100000300000001000000")
        expectFailure { decodeVideoFeedback(valid.copyOf(11)) }
        expectFailure { decodeVideoFeedback(valid.copyOf(13)) }
        expectFailure { decodeVideoFeedback(valid.copyOf().also { it[0] = 2 }) }
        expectFailure { decodeVideoFeedback(valid.copyOf().also { it[1] = 2 }) }
        expectFailure { decodeVideoFeedback(valid.copyOf().also { it[2] = 1 }) }
        expectFailure { encodeVideoFeedback(VideoFeedback(true, -1, 0)) }
        expectFailure { encodeVideoFeedback(VideoFeedback(true, 0, 0x1_0000_0000L)) }
    }

    @Test
    fun notificationsMatchRustFixtureAndRejectMalformedOrUnknownVersions() {
        val notifications = fixture.obj("notifications")
        assertEquals(NOTIFICATION_VERSION, notifications.int("version"))
        assertEquals(FrameKind.NOTIFICATION, FrameKind.fromCode(0x0A))

        val valid = notifications.obj("valid")
        val expected = NotificationPayload(
            version = NOTIFICATION_VERSION,
            appLabel = valid.str("app_label"),
            title = valid.str("title"),
            text = valid.str("text"),
        )
        val payloadHex = valid.str("payload_hex")
        assertEquals(payloadHex, Fixtures.bytesToHex(encodeNotification(expected)))
        assertEquals(valid.str("json"), String(encodeNotification(expected), Charsets.UTF_8))
        assertEquals(expected, decodeNotification(Fixtures.hexToBytes(payloadHex)))

        for (element in notifications.arr("malformed")) {
            val entry = element.jsonObject
            expectFailure {
                decodeNotification(Fixtures.hexToBytes(entry.str("payload_hex")))
            }
        }
        for (element in notifications.arr("unsupported_versions")) {
            val entry = element.jsonObject
            val version = entry.int("version")
            try {
                decodeNotification(Fixtures.hexToBytes(entry.str("payload_hex")))
                fail("expected unsupported version rejection")
            } catch (e: ProtocolException) {
                assertTrue(
                    "unexpected message: ${e.message}",
                    e.message?.contains("unsupported protocol version: $version") == true,
                )
            }
        }
    }

    @Test
    fun pairingAndSessionMessageJsonRoundTrip() {
        val p = fixture.obj("pairing")
        for (field in listOf("hello_json", "response_json", "confirm_host_json", "confirm_companion_json")) {
            val bytes = p.str(field).toByteArray()
            val message = decodePairingMessage(bytes)
            assertEquals(p.str(field), String(encodePairingMessage(message), Charsets.UTF_8))
        }
        val s = fixture.obj("session")
        for (field in listOf("hello_json", "response_json", "confirm_host_json", "confirm_companion_json")) {
            val bytes = s.str(field).toByteArray()
            val message = decodeSessionHandshake(bytes)
            assertEquals(s.str(field), String(encodeSessionHandshake(message), Charsets.UTF_8))
        }
    }
}
