package com.openmirror.server

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.EOFException
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Stock-device control fix: the app cannot inject with its own UID
 * (INJECT_EVENTS is signature-level), so it forwards parsed commands to the
 * shell-UID helper over token-authenticated loopback IPC. These pure-JVM
 * tests pin the command framing, the token check and the bincode parse.
 */
class InjectorProtocolTest {

    @Test
    fun commandsRoundTripThroughHelperFraming() {
        val commands = listOf(
            InjectionCommand.Touch(action = 2, x = 540.5f, y = 1200.25f),
            InjectionCommand.Key(keycode = 4, action = 1),
            InjectionCommand.Scroll(hscroll = 0.0f, vscroll = -1.5f),
        )
        val bytes = ByteArrayOutputStream()
        DataOutputStream(bytes).use { out ->
            commands.forEach { it.writeTo(out) }
        }
        val input = DataInputStream(ByteArrayInputStream(bytes.toByteArray()))
        commands.forEach { assertEquals(it, InjectionCommand.readFrom(input)) }
        try {
            InjectionCommand.readFrom(input)
            throw AssertionError("expected EOF after last command")
        } catch (_: EOFException) {
            // expected
        }
    }

    @Test
    fun unknownCommandTypeIsRejected() {
        try {
            InjectionCommand.readFrom(DataInputStream(ByteArrayInputStream(byteArrayOf(9))))
            throw AssertionError("unknown command type must fail")
        } catch (_: IOException) {
            // expected
        }
    }

    @Test
    fun tokenHexDecodesOnly32Bytes() {
        val hex = "00".repeat(31) + "ff"
        val decoded = decodeInjectorToken(hex)
        assertArrayEquals(ByteArray(31) + byteArrayOf(-1), decoded)
        assertNull("short hex", decodeInjectorToken("00".repeat(31)))
        assertNull("long hex", decodeInjectorToken("00".repeat(33)))
        assertNull("non-hex", decodeInjectorToken("zz" + "00".repeat(31)))
    }

    @Test
    fun tokenComparisonIsExactAndConstantSize() {
        val expected = ByteArray(INJECTOR_TOKEN_LEN) { it.toByte() }
        assertTrue(isInjectorTokenValid(expected, expected.copyOf()))
        assertFalse(isInjectorTokenValid(expected, expected.copyOf().also { it[0] = 99 }))
        assertFalse(isInjectorTokenValid(expected, ByteArray(INJECTOR_TOKEN_LEN - 1)))
        assertFalse(isInjectorTokenValid(expected, ByteArray(INJECTOR_TOKEN_LEN + 1)))
    }

    @Test
    fun parsesDecryptedBincodeControlEvents() {
        // Touch variant 0: [variants][pointer_id][action][x][y] little-endian.
        val touch = ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(0).putInt(0).putInt(1).putFloat(540f).putFloat(1200f)
            .putFloat(1f).putLong(1L).array()
        assertEquals(
            InjectionCommand.Touch(action = 1, x = 540f, y = 1200f),
            parseInjectionCommand(touch),
        )

        // Key variant 1: [variant][keycode][action].
        val key = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(1).putInt(4).putInt(0).putLong(3L).array()
        assertEquals(InjectionCommand.Key(keycode = 4, action = 0), parseInjectionCommand(key))

        // Scroll variant 2: [variant][hscroll][vscroll].
        val scroll = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(2).putFloat(0f).putFloat(-1f).putLong(4L).array()
        assertEquals(
            InjectionCommand.Scroll(hscroll = 0f, vscroll = -1f),
            parseInjectionCommand(scroll),
        )
    }

    @Test
    fun malformedAndNonInjectionEventsAreRejected() {
        assertNull("empty", parseInjectionCommand(ByteArray(0)))
        assertNull("short variant", parseInjectionCommand(byteArrayOf(0, 0, 0)))
        assertNull("short touch", parseInjectionCommand(ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN).putInt(0).array()))
        assertNull("short key", parseInjectionCommand(ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putInt(1).array()))
        assertNull("short scroll", parseInjectionCommand(ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN).putInt(2).array()))
        // Rotate (3), Rekey (4) and Clipboard (5) are not injector commands.
        assertNull(parseInjectionCommand(ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN).putInt(3).array()))
        assertNull(parseInjectionCommand(ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN).putInt(4).array()))
        assertNull(parseInjectionCommand(ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN).putInt(5).array()))
    }
}
