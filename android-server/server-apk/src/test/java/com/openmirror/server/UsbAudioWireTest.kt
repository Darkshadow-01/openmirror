package com.openmirror.server

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Ticket #87 USB audio parity — wire layout, AAD/nonce isolation and the
 * desktop→device ABR feedback envelope must stay byte-aligned with Rust
 * `transport::common` (`decrypt_audio_frame`, `decrypt_capabilities_frame`,
 * `build_abr_feedback_frame`).
 */
class UsbAudioWireTest {

    private val s2d = ByteArray(32) { 9 }
    private val d2s = ByteArray(32) { 3 }

    private fun seal(
        key: ByteArray,
        plaintext: ByteArray,
        seq: Long,
        streamId: Int,
        aad: String,
    ): ByteArray {
        val cipher = Cipher.getInstance("ChaCha20-Poly1305")
        cipher.init(
            Cipher.ENCRYPT_MODE,
            SecretKeySpec(key, "ChaCha20-Poly1305"),
            IvParameterSpec(buildWireNonce(0, seq, streamId)),
        )
        cipher.updateAAD(aad.toByteArray())
        return cipher.doFinal(plaintext)
    }

    private fun open(
        key: ByteArray,
        data: ByteArray,
        seq: Long,
        streamId: Int,
        aad: String,
    ): ByteArray {
        val cipher = Cipher.getInstance("ChaCha20-Poly1305")
        cipher.init(
            Cipher.DECRYPT_MODE,
            SecretKeySpec(key, "ChaCha20-Poly1305"),
            IvParameterSpec(buildWireNonce(0, seq, streamId)),
        )
        cipher.updateAAD(aad.toByteArray())
        return cipher.doFinal(data)
    }

    @Test
    fun audioWireFrameMatchesRustBincodeLayout() {
        val frame = AudioFrame(
            seq = 7,
            timestampUs = 140_000,
            sampleRateHz = AUDIO_OPUS_SAMPLE_RATE_HZ,
            channels = 1,
            opus = byteArrayOf(0x4F, 0x70, 0x75, 0x73, 1, 2, 3),
        )
        val plaintext = encodeAudioFrame(frame)!!
        val encrypted = seal(s2d, plaintext, frame.seq, 2, "openmirror-audio")
        val wire = SocketServer(port = 0)
            .buildAudioWireFrame(frame.seq, frame.timestampUs, encrypted)

        val buf = ByteBuffer.wrap(wire).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(wire.size - 4, buf.int)
        assertEquals(3, buf.int) // FrameType::AudioFrame declaration index
        assertEquals(7L, buf.long)
        assertEquals(140_000L, buf.long)
        assertEquals(2, buf.int) // STREAM_ID_AUDIO
        assertEquals(2, buf.int) // FramePayload::Audio declaration index
        val ctLen = buf.long.toInt()
        assertEquals(plaintext.size, ctLen)
        val ct = ByteArray(ctLen)
        buf.get(ct)
        val tag = ByteArray(16)
        buf.get(tag)
        assertFalse(buf.hasRemaining())

        val opened = open(s2d, ct + tag, 7, 2, "openmirror-audio")
        assertArrayEquals(plaintext, opened)
        val decoded = decodeAudioFrame(opened)!!
        assertEquals(frame.seq, decoded.seq)
        assertEquals(frame.timestampUs, decoded.timestampUs)
        assertEquals(frame.sampleRateHz, decoded.sampleRateHz)
        assertEquals(frame.channels, decoded.channels)
        assertArrayEquals(frame.opus, decoded.opus)
    }

    @Test
    fun capabilityWireFrameMatchesRustBincodeLayout() {
        val caps = CapabilityNegotiation(PROTOCOL_VERSION, androidCapabilities(30), "Android")
        assertTrue(caps.capabilities and CAPABILITY_AUDIO != 0)
        assertTrue(androidCapabilities(28) and CAPABILITY_AUDIO == 0)
        val plaintext = encodeCapabilityNegotiation(caps)!!
        val encrypted = seal(s2d, plaintext, 0, 0, "openmirror-caps")
        val wire = SocketServer(port = 0).buildCapabilityWireFrame(0, encrypted)

        val buf = ByteBuffer.wrap(wire).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(wire.size - 4, buf.int)
        assertEquals(10, buf.int) // FrameType::CapabilityNegotiation index
        assertEquals(0L, buf.long)
        assertEquals(0L, buf.long)
        assertEquals(0, buf.int) // STREAM_ID_HANDSHAKE
        assertEquals(3, buf.int) // FramePayload::Capabilities index
        val ctLen = buf.long.toInt()
        assertEquals(plaintext.size, ctLen)
        val ct = ByteArray(ctLen)
        buf.get(ct)
        val tag = ByteArray(16)
        buf.get(tag)
        assertFalse(buf.hasRemaining())

        val opened = open(s2d, ct + tag, 0, 0, "openmirror-caps")
        assertArrayEquals(plaintext, opened)
        assertEquals(caps, decodeCapabilityNegotiation(opened))
    }

    @Test
    fun abrFeedbackEnvelopeParsesAndUpdatesController() {
        val payload = encodeAbrFeedback(
            AbrFeedback(
                seq = 4,
                rttUs = 0,
                decodeP50Us = 1_500,
                targetBitrateKbps = 6_000,
            )
        )!!
        val sealed = seal(d2s, payload, 1, 2, "openmirror-control")
        val frame = ByteBuffer.allocate(24 + sealed.size).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(FRAME_TYPE_ABR_FEEDBACK)
            .putInt(0) // epoch
            .putLong(1) // seq
            .putInt(2) // control stream
            .putInt(sealed.size - 16)
            .put(sealed)
            .array()

        val parsed = parseControlWire(frame, FRAME_TYPE_ABR_FEEDBACK)
        assertNotNull("ABR feedback envelope must parse", parsed)
        parsed!!
        assertEquals(1L, parsed.seq)
        assertEquals(2, parsed.streamId)
        val opened = open(d2s, parsed.ciphertext + parsed.tag, parsed.seq, parsed.streamId, "openmirror-control")
        val feedback = decodeAbrFeedback(opened)
        assertEquals(AbrFeedback(4, 0, 1_500, 6_000), feedback)

        val controller = AbrRateController()
        assertTrue(controller.applyFeedback(feedback!!))
        assertEquals(6_000, controller.targetKbps)
        // Replayed feedback seq is rejected fail-closed.
        assertFalse(controller.applyFeedback(feedback))
        assertEquals(6_000, controller.targetKbps)
    }
}
