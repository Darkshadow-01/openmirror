package com.openmirror.server

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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
            InjectionCommand.Key(keycode = 29, action = 0, character = "é", modifiers = 0x1),
            InjectionCommand.Scroll(hscroll = 0.0f, vscroll = -1.5f),
            InjectionCommand.Text("héllo 🚀"),
            InjectionCommand.DeviceControl(DEVICE_CONTROL_SCREEN_OFF),
            InjectionCommand.DeviceControl(DEVICE_CONTROL_VOLUME_DOWN),
            InjectionCommand.Rotate(rotation = 1),
            InjectionCommand.Rotate(rotation = 3),
            InjectionCommand.InputMode(INPUT_MODE_UHID),
            InjectionCommand.RelativeMouse(dx = -12, dy = 34, buttons = 0x15),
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
    fun malformedHelperCommandsAreRejectedBeforeAllocation() {
        fun ipc(block: DataOutputStream.() -> Unit): ByteArray =
            ByteArrayOutputStream().also { bytes ->
                DataOutputStream(bytes).use { it.block() }
            }.toByteArray()

        fun assertRejected(label: String, bytes: ByteArray) {
            try {
                InjectionCommand.readFrom(DataInputStream(ByteArrayInputStream(bytes)))
                throw AssertionError("$label must be rejected")
            } catch (_: IOException) {
                // expected
            }
        }

        assertRejected("unknown type", byteArrayOf(9))
        assertRejected("invalid rotate rotation", ipc {
            writeByte(6); writeInt(4)
        })
        assertRejected("negative rotate rotation", ipc {
            writeByte(6); writeInt(-1)
        })
        assertRejected("bad key action", ipc {
            writeByte(1); writeInt(4); writeInt(2); writeInt(0); writeInt(0)
        })
        assertRejected("bad key modifiers", ipc {
            writeByte(1); writeInt(4); writeInt(0); writeInt(0x1000000); writeInt(0)
        })
        assertRejected("multi-codepoint key character", ipc {
            writeByte(1); writeInt(4); writeInt(0); writeInt(0); writeInt(2)
            write("ab".toByteArray())
        })
        assertRejected("oversized key character width", ipc {
            writeByte(1); writeInt(4); writeInt(0); writeInt(0); writeInt(5)
        })
        assertRejected("empty text", ipc {
            writeByte(3); writeInt(0)
        })
        assertRejected("negative text length", ipc {
            writeByte(3); writeInt(-1)
        })
        assertRejected("oversized text length before body", ipc {
            writeByte(3); writeInt(TEXT_INPUT_MAX_BYTES + 1)
        })
        assertRejected("hostile text length before allocation", ipc {
            writeByte(3); writeInt(Int.MAX_VALUE)
        })
        assertRejected("invalid UTF-8 text", ipc {
            writeByte(3); writeInt(2); write(byteArrayOf(0xC3.toByte(), 0x28))
        })
        assertRejected("invalid device control action", ipc {
            writeByte(5); writeInt(DEVICE_CONTROL_ACTION_COUNT)
        })
        assertRejected("negative device control action", ipc {
            writeByte(5); writeInt(-1)
        })
        assertRejected("invalid input mode", ipc {
            writeByte(7); writeInt(INPUT_MODE_UHID + 1)
        })
        assertRejected("negative input mode", ipc {
            writeByte(7); writeInt(-1)
        })
        assertRejected("relative mouse dx overflow", ipc {
            writeByte(8); writeInt(Short.MAX_VALUE + 1); writeInt(0); writeInt(0)
        })
        assertRejected("relative mouse dy overflow", ipc {
            writeByte(8); writeInt(0); writeInt(Short.MIN_VALUE - 1); writeInt(0)
        })
        assertRejected("relative mouse buttons overflow", ipc {
            writeByte(8); writeInt(0); writeInt(0); writeInt(256)
        })
        assertRejected("negative relative mouse buttons", ipc {
            writeByte(8); writeInt(0); writeInt(0); writeInt(-1)
        })

        val valid = ipc { writeByte(3); writeInt(1); write("a".toByteArray()) }
        assertEquals(
            InjectionCommand.Text("a"),
            InjectionCommand.readFrom(DataInputStream(ByteArrayInputStream(valid))),
        )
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
        // Touch variant 0: [variant][pointer_id][action][x][y][pressure][timestamp].
        val touch = ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(0).putInt(0).putInt(1).putFloat(540f).putFloat(1200f)
            .putFloat(1f).putLong(1L).array()
        assertEquals(
            InjectionCommand.Touch(action = 1, x = 540f, y = 1200f),
            parseInjectionCommand(touch),
        )

        // Key variant 1: [variant][keycode][action][Option<char>][modifiers][timestamp].
        assertEquals(
            InjectionCommand.Key(keycode = 4, action = 0),
            parseInjectionCommand(keyPayload(keycode = 4, action = 0)),
        )
        assertEquals(
            InjectionCommand.Key(keycode = 187, action = 1, character = "é", modifiers = 1),
            parseInjectionCommand(keyPayload(keycode = 187, action = 1, char = "é", modifiers = 1)),
        )
        assertEquals(
            InjectionCommand.Key(
                keycode = 29,
                action = 0,
                character = "😀",
                modifiers = 0x1001,
            ),
            parseInjectionCommand(keyPayload(keycode = 29, action = 0, char = "😀", modifiers = 0x1001)),
        )

        // Scroll variant 2: [variant][hscroll][vscroll][timestamp].
        val scroll = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(2).putFloat(0f).putFloat(-1f).putLong(4L).array()
        assertEquals(
            InjectionCommand.Scroll(hscroll = 0f, vscroll = -1f),
            parseInjectionCommand(scroll),
        )

        // Rotate variant 3: [variant][rotation][timestamp] = 16 bytes.
        val rotate = ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(3).putInt(1).putLong(4L).array()
        assertEquals(InjectionCommand.Rotate(rotation = 1), parseInjectionCommand(rotate))

        // Text variant 6: [variant][u64 len][UTF-8 bytes].
        assertEquals(
            InjectionCommand.Text("héllo 🚀"),
            parseInjectionCommand(textPayload("héllo 🚀")),
        )

        // DeviceControl variant 8: [variant][action][timestamp].
        for ((action, wire) in listOf(
            DEVICE_CONTROL_SCREEN_OFF to 0,
            DEVICE_CONTROL_STAY_AWAKE_ON to 1,
            DEVICE_CONTROL_STAY_AWAKE_OFF to 2,
            DEVICE_CONTROL_POWER to 3,
            DEVICE_CONTROL_VOLUME_UP to 4,
            DEVICE_CONTROL_VOLUME_DOWN to 5,
        )) {
            assertEquals(
                InjectionCommand.DeviceControl(action),
                parseInjectionCommand(deviceControlPayload(wire)),
            )
        }

        // InputMode variant 9: [variant][mode][timestamp] = 16 bytes.
        assertEquals(
            InjectionCommand.InputMode(INPUT_MODE_INJECTED),
            parseInjectionCommand(inputModePayload(INPUT_MODE_INJECTED)),
        )
        assertEquals(
            InjectionCommand.InputMode(INPUT_MODE_UHID),
            parseInjectionCommand(inputModePayload(INPUT_MODE_UHID)),
        )

        // RelativeMouse variant 10: [variant][dx i16][dy i16][buttons u8][timestamp u64] = 17 bytes.
        assertEquals(
            InjectionCommand.RelativeMouse(dx = -32768, dy = 32767, buttons = 0b0001_0101),
            parseInjectionCommand(relativeMousePayload(-32768, 32767, 0b0001_0101)),
        )
    }

    @Test
    fun malformedAndNonInjectionEventsAreRejected() {
        assertNull("empty", parseInjectionCommand(ByteArray(0)))
        assertNull("short variant", parseInjectionCommand(byteArrayOf(0, 0, 0)))
        assertNull("short touch", parseInjectionCommand(ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN).putInt(0).array()))
        assertNull("short key", parseInjectionCommand(ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putInt(1).array()))
        assertNull("short scroll", parseInjectionCommand(ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN).putInt(2).array()))
        // Rekey (4) and Clipboard (5) are not injector commands.
        assertNull(parseInjectionCommand(ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN).putInt(3).array()))
        assertNull(parseInjectionCommand(ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN).putInt(4).array()))
        assertNull(parseInjectionCommand(ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN).putInt(5).array()))
        assertNull("short text", parseInjectionCommand(ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(6).array()))
        assertNull("short device control", parseInjectionCommand(ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN).putInt(8).array()))
        assertNull("short input mode", parseInjectionCommand(ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(9).array()))
        assertNull("short relative mouse", parseInjectionCommand(ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(10).array()))
    }

    @Test
    fun injectionPayloadBoundsAreExactAndFailClosed() {
        fun touch(
            pointerId: Int = 0,
            action: Int = 0,
            x: Float = 10f,
            y: Float = 20f,
            pressure: Float = 1f,
        ) = ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(0).putInt(pointerId).putInt(action).putFloat(x).putFloat(y)
            .putFloat(pressure).putLong(1L).array()

        assertNotNull(parseInjectionCommand(touch()))
        assertNull("truncated touch", parseInjectionCommand(touch().copyOf(31)))
        assertNull("trailing touch", parseInjectionCommand(touch() + 0))
        assertNull("negative pointer", parseInjectionCommand(touch(pointerId = -1)))
        assertNull("invalid touch action", parseInjectionCommand(touch(action = 4)))
        assertNull("negative x", parseInjectionCommand(touch(x = -1f)))
        assertNull("NaN x", parseInjectionCommand(touch(x = Float.NaN)))
        assertNull("infinite y", parseInjectionCommand(touch(y = Float.POSITIVE_INFINITY)))
        assertNull("pressure above 1", parseInjectionCommand(touch(pressure = 1.1f)))
        assertNull("NaN pressure", parseInjectionCommand(touch(pressure = Float.NaN)))

        assertNotNull(parseInjectionCommand(keyPayload(4, 0)))
        assertNotNull(parseInjectionCommand(keyPayload(4, 0, char = "A")))
        assertNotNull(parseInjectionCommand(keyPayload(4, 0, char = "😀")))
        assertNull("truncated key", parseInjectionCommand(keyPayload(4, 0).copyOf(24)))
        assertNull("trailing key", parseInjectionCommand(keyPayload(4, 0) + 0))
        assertNull("invalid key action", parseInjectionCommand(keyPayload(4, 2)))
        assertNull("zero keycode", parseInjectionCommand(keyPayload(0, 0)))
        assertNull("negative keycode", parseInjectionCommand(keyPayload(-1, 0)))
        val badTag = keyPayload(4, 0).also { it[12] = 2 }
        assertNull("bad Option<char> tag", parseInjectionCommand(badTag))
        val badChar = keyPayload(4, 0, char = "A").also { it[13] = 0xC3.toByte() }
        assertNull("invalid UTF-8 char", parseInjectionCommand(badChar))
        assertNull("invalid modifier bits", parseInjectionCommand(keyPayload(4, 0, modifiers = 0x1000000)))
        assertNull("negative modifiers", parseInjectionCommand(keyPayload(4, 0, modifiers = -1)))
        assertNotNull(
            "combined modifier bits",
            parseInjectionCommand(keyPayload(4, 0, modifiers = 0x1 or 0x1000 or 0x10000)),
        )

        assertNotNull(parseInjectionCommand(textPayload("hello")))
        assertNotNull(parseInjectionCommand(textPayload("é".repeat(TEXT_INPUT_MAX_BYTES / 2))))
        assertNotNull(parseInjectionCommand(textPayload("a".repeat(TEXT_INPUT_MAX_BYTES))))
        assertNull("empty text", parseInjectionCommand(textPayload("")))
        assertNull("oversized text", parseInjectionCommand(textPayload("a".repeat(TEXT_INPUT_MAX_BYTES + 1))))
        assertNull(
            "oversized text length before body",
            parseInjectionCommand(rawTextPayload(TEXT_INPUT_MAX_BYTES + 1L)),
        )
        assertNull("hostile text length", parseInjectionCommand(rawTextPayload(Long.MAX_VALUE)))
        assertNull("negative text length", parseInjectionCommand(rawTextPayload(-1L)))
        assertNull("truncated text header", parseInjectionCommand(ByteArray(11)))
        assertNull("truncated text body", parseInjectionCommand(textPayload("hello").copyOf(16)))
        assertNull("trailing text", parseInjectionCommand(textPayload("hello") + 0))
        val badUtf8Text = ByteBuffer.allocate(14).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(6).putLong(2).put(byteArrayOf(0xC3.toByte(), 0x28)).array()
        assertNull("invalid UTF-8 text", parseInjectionCommand(badUtf8Text))

        fun rotate(rotation: Int = 1) = ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(3).putInt(rotation).putLong(4L).array()
        assertNotNull(parseInjectionCommand(rotate()))
        assertNotNull(parseInjectionCommand(rotate(0)))
        assertNotNull(parseInjectionCommand(rotate(3)))
        assertNull("truncated rotate", parseInjectionCommand(rotate().copyOf(15)))
        assertNull("trailing rotate", parseInjectionCommand(rotate() + 0))
        assertNull("negative rotate", parseInjectionCommand(rotate(-1)))
        assertNull("rotation above 3", parseInjectionCommand(rotate(4)))
        assertNull("rotation 90 is out of range", parseInjectionCommand(rotate(90)))

        val scroll = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(2).putFloat(0f).putFloat(-1f).putLong(4L).array()
        assertNotNull(parseInjectionCommand(scroll))
        assertNull("truncated scroll", parseInjectionCommand(scroll.copyOf(19)))
        assertNull("trailing scroll", parseInjectionCommand(scroll + 0))
        assertNull(
            "NaN scroll",
            parseInjectionCommand(
                ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
                    .putInt(2).putFloat(Float.NaN).putFloat(0f).putLong(1L).array(),
            ),
        )
        assertNull("oversized payload", parseInjectionCommand(ByteArray(64)))

        assertNotNull(parseInjectionCommand(deviceControlPayload(DEVICE_CONTROL_POWER)))
        assertNull("truncated device control", parseInjectionCommand(deviceControlPayload(0).copyOf(15)))
        assertNull("trailing device control", parseInjectionCommand(deviceControlPayload(0) + 0))
        assertNull("invalid device control action", parseInjectionCommand(deviceControlPayload(DEVICE_CONTROL_ACTION_COUNT)))
        assertNull("negative device control action", parseInjectionCommand(deviceControlPayload(-1)))

        assertNotNull(parseInjectionCommand(inputModePayload(INPUT_MODE_UHID)))
        assertNull("truncated input mode", parseInjectionCommand(inputModePayload(INPUT_MODE_UHID).copyOf(15)))
        assertNull("trailing input mode", parseInjectionCommand(inputModePayload(INPUT_MODE_UHID) + 0))
        assertNull("invalid input mode", parseInjectionCommand(inputModePayload(2)))
        assertNull("negative input mode", parseInjectionCommand(inputModePayload(-1)))

        assertNotNull(parseInjectionCommand(relativeMousePayload(1, -1, 1)))
        assertNull("truncated relative mouse", parseInjectionCommand(relativeMousePayload(1, -1, 1).copyOf(16)))
        assertNull("trailing relative mouse", parseInjectionCommand(relativeMousePayload(1, -1, 1) + 0))

        assertEquals(26, deviceControlKeycode(DEVICE_CONTROL_POWER))
        assertEquals(24, deviceControlKeycode(DEVICE_CONTROL_VOLUME_UP))
        assertEquals(25, deviceControlKeycode(DEVICE_CONTROL_VOLUME_DOWN))
        assertNull(deviceControlKeycode(DEVICE_CONTROL_SCREEN_OFF))
        assertNull(deviceControlKeycode(DEVICE_CONTROL_STAY_AWAKE_ON))
        assertNull(deviceControlKeycode(DEVICE_CONTROL_ACTION_COUNT))
    }

    private fun keyPayload(
        keycode: Int,
        action: Int,
        char: String? = null,
        modifiers: Int = 0,
    ): ByteArray {
        val charBytes = char?.toByteArray(Charsets.UTF_8)
        val size = 4 + 4 + 4 + 1 + (charBytes?.size ?: 0) + 4 + 8
        val buf = ByteBuffer.allocate(size).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(1).putInt(keycode).putInt(action)
            .put((if (charBytes == null) 0 else 1).toByte())
        if (charBytes != null) buf.put(charBytes)
        buf.putInt(modifiers).putLong(3L)
        return buf.array()
    }

    private fun deviceControlPayload(action: Int): ByteArray =
        ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(8).putInt(action).putLong(5L).array()

    private fun inputModePayload(mode: Int): ByteArray =
        ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(9).putInt(mode).putLong(5L).array()

    private fun relativeMousePayload(dx: Int, dy: Int, buttons: Int): ByteArray =
        ByteBuffer.allocate(17).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(10).putShort(dx.toShort()).putShort(dy.toShort())
            .put(buttons.toByte()).putLong(5L).array()

    private fun rawTextPayload(length: Long): ByteArray =
        ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(6).putLong(length).array()

    private fun textPayload(text: String): ByteArray {
        val bytes = text.toByteArray(Charsets.UTF_8)
        return ByteBuffer.allocate(12 + bytes.size).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(6).putLong(bytes.size.toLong()).put(bytes).array()
    }
}
