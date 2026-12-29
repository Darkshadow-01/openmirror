package com.openmirror.protocol

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.fail
import org.junit.Test

private fun expectWireFailure(block: () -> Unit) {
    try {
        block()
        fail("expected ProtocolException")
    } catch (_: ProtocolException) {
        // expected
    }
}

class WireTest {
    @Test
    fun frameCodecHandlesPartialFeedsAndBufferedFrames() {
        val first = Frame(FrameKind.VIDEO, byteArrayOf(1, 2, 3, 4, 5))
        val second = Frame(FrameKind.HEARTBEAT, ByteArray(0))
        val bytes = encodeFrame(first) + encodeFrame(second)

        val decoder = FrameDecoder()
        decoder.feed(bytes.copyOfRange(0, 3))
        assertNull(decoder.tryDecode())
        decoder.feed(bytes.copyOfRange(3, 9))
        assertNull(decoder.tryDecode())
        decoder.feed(bytes.copyOfRange(9, bytes.size))
        assertEquals(first, decoder.tryDecode())
        assertEquals(second, decoder.tryDecode())
        assertNull(decoder.tryDecode())

        // Byte-at-a-time feed.
        val other = FrameDecoder()
        for (byte in encodeFrame(first)) {
            other.feed(byteArrayOf(byte))
            val maybe = other.tryDecode()
            if (maybe != null) assertEquals(first, maybe)
        }
        assertNull(other.tryDecode())
    }

    @Test
    fun frameCodecRejectsOversizedAndUnknownKinds() {
        val oversizedLength = byteArrayOf(
            ((MAX_FRAME_SIZE + 1) and 0xFF).toByte(),
            (((MAX_FRAME_SIZE + 1) ushr 8) and 0xFF).toByte(),
            (((MAX_FRAME_SIZE + 1) ushr 16) and 0xFF).toByte(),
            (((MAX_FRAME_SIZE + 1) ushr 24) and 0xFF).toByte(),
            FrameKind.VIDEO.code.toByte(),
        )
        val decoder = FrameDecoder()
        decoder.feed(oversizedLength)
        expectWireFailure { decoder.tryDecode() }

        expectWireFailure { encodeFrame(Frame(FrameKind.VIDEO, ByteArray(MAX_FRAME_SIZE + 1))) }

        val invalidKind = FrameDecoder()
        invalidKind.feed(byteArrayOf(0, 0, 0, 0, 0x7F))
        expectWireFailure { invalidKind.tryDecode() }
    }

    @Test
    fun controlEnvelopeRejectsMalformedPayloads() {
        val valid = encodeControl(ControlEvent.Nav(NavAction.HOME))
        expectWireFailure { decodeControl(valid.copyOfRange(0, valid.size - 1)) }
        expectWireFailure { decodeControl(byteArrayOf(9, 0, 0, 0)) }
        expectWireFailure { decodeControl(ByteArray(0)) }
        expectWireFailure {
            encodeControl(ControlEvent.Rotate(-1))
        }
        expectWireFailure {
            encodeControl(ControlEvent.Rotate(0x10000))
        }
        expectWireFailure {
            encodeControl(
                ControlEvent.Key(KeyEvent(1, KeyAction.DOWN, "AB", 0)),
            )
        }
        expectWireFailure {
            encodeControl(
                ControlEvent.Key(KeyEvent(1, KeyAction.DOWN, "", 0)),
            )
        }

        // bincode default ignores trailing bytes; Kotlin parity matches.
        assertArrayEquals(
            valid,
            encodeControl(decodeControl(valid + byteArrayOf(0, 0))),
        )
    }
}
