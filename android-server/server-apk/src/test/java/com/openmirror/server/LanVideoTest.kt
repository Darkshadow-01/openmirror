package com.openmirror.server

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import tech.kwik.core.QuicConnection
import tech.kwik.core.QuicStream
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.OutputStream
import java.lang.reflect.Proxy
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Phase 2 LAN video sender (#80): bincode `QuicVideoFrame` payload bounds,
 * encrypted stream-1 envelope framing against an independent test receiver,
 * authorization/capability/replay gating, and the bounded non-blocking pump.
 */
class LanVideoTest {

    private val secret = ByteArray(32) { (it + 1).toByte() }
    private val peerPub = ByteArray(32) { (it + 33).toByte() }
    private val s2dKey: ByteArray by lazy {
        hkdfSha256(
            "openmirror-v1".toByteArray(),
            secret,
            "openmirror-v1-s2d-enc".toByteArray(),
            32,
        )
    }

    private fun session(server: QuicLanServer): QuicLanServer.Session {
        val connection = java.lang.reflect.Proxy.newProxyInstance(
            QuicConnection::class.java.classLoader,
            arrayOf(QuicConnection::class.java),
        ) { _, _, _ -> null } as QuicConnection
        return server.Session(connection).also { it.installKeys(peerPub, secret) }
    }

    private fun frame(
        seq: Long = 1,
        ts: Long = 123_456,
        keyframe: Boolean = true,
        width: Int = 1080,
        height: Int = 2400,
        data: ByteArray = byteArrayOf(1, 2, 3, 4),
        codec: Int = VIDEO_CODEC_H264,
    ): QuicVideoFrame = QuicVideoFrame(
        seq = seq,
        timestampUs = ts,
        codec = codec,
        isKeyframe = keyframe,
        width = width,
        height = height,
        data = data,
    )

    @Test
    fun videoPayloadMatchesRustQuicVideoFrameBincodeLayout() {
        val encoded = encodeLanVideoFrame(frame())
        assertNotNull(encoded)
        val expected = ByteBuffer.allocate(38).order(ByteOrder.LITTLE_ENDIAN)
            .putLong(1)
            .putLong(123_456)
            .put(0)
            .put(1)
            .putInt(1080)
            .putInt(2400)
            .putLong(4)
            .put(byteArrayOf(1, 2, 3, 4))
            .array()
        assertArrayEquals(expected, encoded)

        val pFrame = encodeLanVideoFrame(frame(keyframe = false))
        assertNotNull(pFrame)
        assertEquals(0, pFrame!![17].toInt())
    }

    @Test
    fun videoPayloadBoundsFailClosedAndFitLangEnvelopeCap() {
        val maxData = ByteArray(LAN_VIDEO_MAX_DATA_BYTES)
        val encodedMax = encodeLanVideoFrame(frame(data = maxData))
        assertNotNull(encodedMax)
        assertEquals(LAN_VIDEO_MAX_PAYLOAD_BYTES, encodedMax!!.size)
        // Max payload + 24B envelope header + 16B tag is exactly the 4 MiB cap.
        assertEquals(LAN_MAX_FRAME_BYTES, encodedMax.size + 24 + 16)

        assertNull(encodeLanVideoFrame(frame(seq = -1)))
        assertNull(encodeLanVideoFrame(frame(ts = -1)))
        assertNull(encodeLanVideoFrame(frame().copy(codec = 2)))
        assertNull(encodeLanVideoFrame(frame().copy(codec = 255)))
        assertNotNull(encodeLanVideoFrame(frame().copy(codec = VIDEO_CODEC_H265)))
        assertNull(encodeLanVideoFrame(frame(width = 0)))
        assertNull(encodeLanVideoFrame(frame(height = 0)))
        assertNull(encodeLanVideoFrame(frame(width = -1)))
        assertNull(encodeLanVideoFrame(frame(data = ByteArray(0))))
        assertNull(encodeLanVideoFrame(frame(data = ByteArray(LAN_VIDEO_MAX_DATA_BYTES + 1))))
    }

    @Test
    fun authorizedSessionFramesEncryptedVideoForTestReceiver() {
        val server = QuicLanServer()
        val session = session(server)
        session.setCapabilities(CAPABILITY_VIDEO)
        session.setAuthorized(true)

        val out = ByteArrayOutputStream()
        assertTrue(
            session.attachWriter(LanChannel.VIDEO) { wire -> writeLanFrame(out, wire) }
        )
        val first = frame(seq = 7, ts = 11, keyframe = true, data = byteArrayOf(9, 8, 7))
        val second = frame(
            seq = 8, ts = 22, keyframe = false, data = byteArrayOf(6, 5),
            codec = VIDEO_CODEC_H265,
        )
        assertTrue(session.sendVideo(first))
        assertTrue(session.sendVideo(second))
        assertFalse(out.size() == 0)

        val input = ByteArrayInputStream(out.toByteArray())
        val receiver = TestLanVideoReceiver(s2dKey)
        val body0 = readLanFrame(input)
        assertNotNull(body0)
        assertTrue(receiver.receive(body0!!))
        val body1 = readLanFrame(input)
        assertNotNull(body1)
        assertTrue(receiver.receive(body1!!))
        assertEquals(0, input.available())

        assertEquals(listOf(0L, 1L), receiver.envelopeSeqs)
        val decoded0 = receiver.frames[0]
        assertEquals(first.seq, decoded0.seq)
        assertEquals(first.timestampUs, decoded0.timestampUs)
        assertEquals(VIDEO_CODEC_H264, decoded0.codec)
        assertEquals(first.isKeyframe, decoded0.isKeyframe)
        assertEquals(first.width, decoded0.width)
        assertEquals(first.height, decoded0.height)
        assertArrayEquals(first.data, decoded0.data)
        assertFalse(receiver.frames[1].isKeyframe)
        assertEquals(VIDEO_CODEC_H265, receiver.frames[1].codec)

        // Replay of the first envelope is rejected before decryption.
        assertFalse(receiver.receive(body0))
        // Tampering the AEAD tag fails authentication.
        assertFalse(
            TestLanVideoReceiver(s2dKey).receive(
                body0.copyOf().also { it[it.size - 1] = (it[it.size - 1] + 1).toByte() }
            )
        )
        // Wrong key fails authentication.
        assertFalse(TestLanVideoReceiver(ByteArray(32) { 5 }).receive(body0))
    }

    @Test
    fun unauthorizedUnnegotiatedOrUnattachedSessionsCannotSendVideo() {
        val server = QuicLanServer()
        val unauthorized = session(server)
        unauthorized.setCapabilities(CAPABILITY_VIDEO)
        val out = ByteArrayOutputStream()
        assertTrue(
            unauthorized.attachWriter(LanChannel.VIDEO) { wire -> writeLanFrame(out, wire) }
        )
        assertFalse(unauthorized.sendVideo(frame()))
        assertEquals(0, out.size())

        // Negotiated capability masks that omit video gate the channel closed.
        val local = androidCapabilityNegotiation("Android", 33)!!
        val remoteWithoutVideo = CapabilityNegotiation(
            PROTOCOL_VERSION,
            CAPABILITY_AUDIO or CAPABILITY_CONTROL,
            "Desktop",
        )
        val negotiated = negotiateCapabilities(local, remoteWithoutVideo)!!
        assertEquals(0, negotiated and CAPABILITY_VIDEO)
        val noVideo = session(server)
        noVideo.setCapabilities(negotiated)
        noVideo.setAuthorized(true)
        assertFalse(noVideo.attachWriter(LanChannel.VIDEO) { true })
        assertFalse(noVideo.sendVideo(frame()))

        val noStream = session(server)
        noStream.setCapabilities(CAPABILITY_VIDEO)
        noStream.setAuthorized(true)
        assertFalse(noStream.sendVideo(frame()))

        assertFalse(server.sendVideo(frame()))
        assertFalse(server.offerVideo(frame()))
    }

    @Test
    fun videoPumpBoundsQueueAndDrainsInOrder() {
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val drained = CountDownLatch(3)
        val seen = Collections.synchronizedList(mutableListOf<Long>())
        val pump = LanVideoPump(capacity = 2) { value ->
            started.countDown()
            release.await(2, TimeUnit.SECONDS)
            seen += value.seq
            drained.countDown()
            true
        }
        pump.start()
        try {
            assertTrue(pump.offer(frame(seq = 0)))
            assertTrue(started.await(2, TimeUnit.SECONDS))
            // Worker is blocked in send, so the bounded queue holds exactly two.
            assertTrue(pump.offer(frame(seq = 1)))
            assertTrue(pump.offer(frame(seq = 2)))
            assertFalse(pump.offer(frame(seq = 3)))
            release.countDown()
            assertTrue(drained.await(2, TimeUnit.SECONDS))
            assertEquals(listOf(0L, 1L, 2L), seen.toList())
        } finally {
            pump.stop()
        }
        assertFalse(pump.offer(frame(seq = 4)))
    }

    @Test
    fun videoCapabilitiesAreWrittenOnTheHandshakeStream() {
        val support = VideoCodecSupport(
            codec = VIDEO_CODEC_H264,
            maxWidth = 1920,
            maxHeight = 1080,
            maxFps = 60,
            minBitrateKbps = 1_000,
            maxBitrateKbps = 25_000,
        )
        val caps = VideoCapabilities(listOf(support))
        val server = QuicLanServer(videoCapabilities = caps)
        val session = session(server)
        val out = ByteArrayOutputStream()
        session.attachHandshake(fakeStream(out, ByteArrayInputStream(ByteArray(0))))
        session.setCapabilities(CAPABILITY_VIDEO)
        // Capability reports are withheld until the desktop is authorized.
        assertFalse(server.sendVideoCapabilities(session))
        assertEquals(0, out.size())
        session.setAuthorized(true)
        assertTrue(server.sendVideoCapabilities(session))

        val input = ByteArrayInputStream(out.toByteArray())
        val body = readLanFrame(input)
        assertNotNull(body)
        assertEquals(
            FRAME_TYPE_VIDEO_CAPABILITIES,
            ByteBuffer.wrap(body!!, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int,
        )
        assertEquals(
            caps,
            decodeVideoCapabilities(body.copyOfRange(4, body.size)),
        )
        assertNull(readLanFrame(input))

        // Video capability report fails closed when video was not negotiated.
        val unnegotiated = session(server)
        val noVideoOut = ByteArrayOutputStream()
        unnegotiated.attachHandshake(fakeStream(noVideoOut, ByteArrayInputStream(ByteArray(0))))
        unnegotiated.setCapabilities(CAPABILITY_CONTROL)
        unnegotiated.setAuthorized(true)
        assertFalse(server.sendVideoCapabilities(unnegotiated))
        assertEquals(0, noVideoOut.size())

        // Invalid/duplicate advertised codecs fail closed instead of mis-reporting.
        val invalid = QuicLanServer(videoCapabilities = VideoCapabilities(listOf(support, support)))
        val invalidSession = session(invalid)
        val invalidOut = ByteArrayOutputStream()
        invalidSession.attachHandshake(fakeStream(invalidOut, ByteArrayInputStream(ByteArray(0))))
        invalidSession.setCapabilities(CAPABILITY_VIDEO)
        invalidSession.setAuthorized(true)
        assertFalse(invalid.sendVideoCapabilities(invalidSession))
        assertEquals(0, invalidOut.size())
    }

    @Test
    fun videoSettingsRequireAuthorizationNegotiationAndValidBounds() {
        val server = QuicLanServer()
        val applied = mutableListOf<VideoSettings>()
        server.onVideoSettings = { settings ->
            applied += settings
            true
        }
        val live = session(server)
        val valid = VideoSettings(
            codec = VIDEO_CODEC_H265,
            maxSize = 1920,
            maxFps = 60,
            bitrateKbps = 12_000,
        )
        val payload = encodeVideoSettings(valid)!!
        assertFalse(server.applyVideoSettings(live, payload))
        live.setCapabilities(CAPABILITY_CONTROL)
        live.setAuthorized(true)
        assertFalse(server.applyVideoSettings(live, payload))
        assertTrue(applied.isEmpty())

        live.setCapabilities(CAPABILITY_VIDEO)
        assertTrue(server.applyVideoSettings(live, payload))
        assertEquals(listOf(valid), applied.toList())

        // Malformed/trailing/out-of-range settings fail closed without invoking the encoder.
        applied.clear()
        assertFalse(server.applyVideoSettings(live, payload.copyOf(payload.size - 1)))
        assertFalse(server.applyVideoSettings(live, payload + byteArrayOf(0)))
        assertFalse(server.applyVideoSettings(live, payload.copyOf().also { it[4] = 1 }))
        val outOfRange = ByteBuffer.allocate(11).order(ByteOrder.LITTLE_ENDIAN)
            .put(VIDEO_CODEC_H264.toByte())
            .putInt(1920)
            .putShort(60)
            .putInt(999)
            .array()
        assertFalse(server.applyVideoSettings(live, outOfRange))
        assertTrue(applied.isEmpty())

        // Encoder refusal is propagated (no false success acknowledgement).
        server.onVideoSettings = { false }
        assertFalse(server.applyVideoSettings(live, payload))
    }

    private fun fakeStream(
        out: OutputStream,
        input: ByteArrayInputStream,
    ): QuicStream = Proxy.newProxyInstance(
        QuicStream::class.java.classLoader,
        arrayOf(QuicStream::class.java),
    ) { _, method, _ ->
        when (method.name) {
            "getOutputStream" -> out
            "getInputStream" -> input
            else -> null
        }
    } as QuicStream

    private data class DecodedVideo(
        val seq: Long,
        val timestampUs: Long,
        val codec: Int,
        val isKeyframe: Boolean,
        val width: Int,
        val height: Int,
        val data: ByteArray,
    )

    /** Independent receiver parsing the encrypted stream-1 envelope + bincode payload. */
    private class TestLanVideoReceiver(private val key: ByteArray) {
        val envelopeSeqs = mutableListOf<Long>()
        val frames = mutableListOf<DecodedVideo>()
        private var lastSeq = -1L

        fun receive(body: ByteArray): Boolean {
            val wire = parseControlWire(body, FRAME_TYPE_VIDEO) ?: return false
            if (wire.epoch != 0 || wire.streamId != LanChannel.VIDEO) return false
            if (wire.seq <= lastSeq) return false
            val plaintext = openLanPayload(
                key, wire.epoch, wire.seq, wire.streamId, wire.ciphertext + wire.tag,
            ) ?: return false
            val frame = decode(plaintext) ?: return false
            lastSeq = wire.seq
            envelopeSeqs += wire.seq
            frames += frame
            return true
        }

        private fun decode(payload: ByteArray): DecodedVideo? {
            if (payload.size < 34) return null
            val buf = ByteBuffer.wrap(payload).order(ByteOrder.LITTLE_ENDIAN)
            val seq = buf.long
            val ts = buf.long
            if (seq < 0 || ts < 0) return null
            val codec = buf.get().toInt() and 0xff
            val keyByte = buf.get().toInt() and 0xff
            if (codec != VIDEO_CODEC_H264 && codec != VIDEO_CODEC_H265) return null
            val keyframe = when (keyByte) {
                0 -> false
                1 -> true
                else -> return null
            }
            val width = buf.int
            val height = buf.int
            val len = buf.long
            if (width <= 0 || height <= 0) return null
            if (len < 1 || len > buf.remaining().toLong()) return null
            val data = ByteArray(len.toInt())
            buf.get(data)
            if (buf.hasRemaining()) return null
            return DecodedVideo(seq, ts, codec, keyframe, width, height, data)
        }
    }
}
