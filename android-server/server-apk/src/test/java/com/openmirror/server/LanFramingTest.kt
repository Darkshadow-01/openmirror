package com.openmirror.server

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

class LanFramingTest {

    @Test
    fun channelsMatchRustStreamIdTable() {
        assertEquals(0, LanChannel.HANDSHAKE)
        assertEquals(1, LanChannel.VIDEO)
        assertEquals(2, LanChannel.AUDIO)
        assertEquals(3, LanChannel.CONTROL)
        assertEquals(4, LanChannel.CLIPBOARD)
        assertEquals(5, LanChannel.NOTIFICATIONS)
        assertEquals(6, LanChannel.FILE_TRANSFER)
        assertTrue(LanChannel.isValid(6))
        assertTrue(!LanChannel.isValid(7))
        assertTrue(!LanChannel.isValid(-1))
    }

    @Test
    fun framesRoundTripOverStreams() {
        val out = ByteArrayOutputStream()
        val payloads = listOf(byteArrayOf(1, 2, 3), ByteArray(4096) { it.toByte() })
        for (p in payloads) assertTrue(writeLanFrame(out, p))
        val input = ByteArrayInputStream(out.toByteArray())
        assertArrayEquals(payloads[0], readLanFrame(input))
        assertArrayEquals(payloads[1], readLanFrame(input))
        assertNull(readLanFrame(input))
    }

    @Test
    fun zeroAndOversizedLengthsAreRejected() {
        fun lenBytes(n: Int) = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(n).array()
        assertNull(readLanFrame(ByteArrayInputStream(lenBytes(0))))
        assertNull(readLanFrame(ByteArrayInputStream(lenBytes(-1))))
        assertNull(readLanFrame(ByteArrayInputStream(lenBytes(LAN_MAX_FRAME_BYTES + 1))))
        assertTrue(!writeLanFrame(ByteArrayOutputStream(), ByteArray(0)))
        assertTrue(!writeLanFrame(ByteArrayOutputStream(), ByteArray(LAN_MAX_FRAME_BYTES + 1)))
    }

    @Test
    fun truncatedFrameIsRejected() {
        val out = ByteArrayOutputStream()
        out.write(ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(8).array())
        out.write(byteArrayOf(1, 2, 3))
        assertNull(readLanFrame(ByteArrayInputStream(out.toByteArray())))
    }

    @Test
    fun lanPayloadRoundTripsAndRejectsTamperingOrWrongChannel() {
        val key = ByteArray(32) { (it + 1).toByte() }
        val plaintext = "clipboard payload".toByteArray()
        val sealed = sealLanPayload(key, 0, 7, LanChannel.CLIPBOARD, plaintext)
        assertNotNull(sealed)
        assertArrayEquals(
            plaintext,
            openLanPayload(key, 0, 7, LanChannel.CLIPBOARD, sealed!!),
        )
        // Wrong channel (different AAD + nonce) must fail authentication.
        assertNull(openLanPayload(key, 0, 7, LanChannel.NOTIFICATIONS, sealed))
        // Tampered tag must fail.
        val tampered = sealed.copyOf().also { it[it.size - 1] = (it[it.size - 1] + 1).toByte() }
        assertNull(openLanPayload(key, 0, 7, LanChannel.CLIPBOARD, tampered))
        // Invalid key length / channel reject before touching JCA.
        assertNull(sealLanPayload(ByteArray(16), 0, 0, LanChannel.CLIPBOARD, plaintext))
        assertNull(sealLanPayload(key, 0, 0, 9, plaintext))
        assertNull(openLanPayload(key, 0, 0, LanChannel.CLIPBOARD, ByteArray(15)))
    }

    @Test
    fun envelopeParsesWithSharedUsbControlParser() {
        val key = ByteArray(32) { 3 }
        val plaintext = byteArrayOf(9, 8, 7, 6)
        val sealed = sealLanPayload(key, 1, 42, LanChannel.AUDIO, plaintext)!!
        val frame = buildLanFrame(FRAME_TYPE_AUDIO, 1, 42, LanChannel.AUDIO, sealed)
        assertNotNull(frame)

        val wire = parseControlWire(frame!!, FRAME_TYPE_AUDIO)
        assertNotNull(wire)
        val parsed = wire!!
        assertEquals(1, parsed.epoch)
        assertEquals(42L, parsed.seq)
        assertEquals(LanChannel.AUDIO, parsed.streamId)
        assertNull(parseControlWire(frame, FRAME_TYPE_NOTIFICATION))

        val reopened = openLanPayload(
            key, parsed.epoch, parsed.seq, parsed.streamId, parsed.ciphertext + parsed.tag
        )
        assertArrayEquals(plaintext, reopened)
    }
}
