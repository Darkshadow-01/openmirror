package com.openmirror.app

import com.openmirror.protocol.Frame
import com.openmirror.protocol.FrameKind
import com.openmirror.protocol.encodeFrame
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.PipedInputStream
import java.io.PipedOutputStream

class UsbAccessoryLinkTest {
    @Test
    fun sendWritesEncodedFramesAndReceiveDecodesTheSameWireFrames() {
        val inbound = Frame(FrameKind.HEARTBEAT, byteArrayOf(1, 2, 3))
        val input = ByteArrayInputStream(encodeFrame(inbound))
        val output = ByteArrayOutputStream()
        val link = UsbAccessoryLink(input, output)
        try {
            assertEquals(inbound, link.receive(500))
            try {
                link.receive(500)
                fail("expected closed USB link")
            } catch (_: LinkException) {
                // reader reached EOF after the frame
            }
            val outbound = Frame(FrameKind.CONTROL, byteArrayOf(9, 8, 7))
            link.send(outbound)
            assertTrue(output.toByteArray().contentEquals(encodeFrame(outbound)))
        } finally {
            link.close()
        }
    }

    @Test
    fun receiveTimesOutAsNullWithoutClosingABlockingUsbStream() {
        val writer = PipedOutputStream()
        val link = UsbAccessoryLink(PipedInputStream(writer), ByteArrayOutputStream())
        try {
            assertNull(link.receive(80))
        } finally {
            link.close()
            writer.close()
        }
    }
}
