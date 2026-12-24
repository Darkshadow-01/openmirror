package com.openmirror.server

import java.io.DataInput
import java.io.DataOutput
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest

/** Per-deploy loopback IPC token between the app and the shell-UID injector. */
internal const val INJECTOR_TOKEN_LEN = 32

/**
 * One normalized input command sent from the trusted app process to the
 * shell-UID injector helper over their authenticated loopback connection.
 */
internal sealed class InjectionCommand {
    data class Touch(val action: Int, val x: Float, val y: Float) : InjectionCommand()
    data class Key(
        val keycode: Int,
        val action: Int,
        val character: String? = null,
        val modifiers: Int = 0,
    ) : InjectionCommand()
    data class Scroll(val hscroll: Float, val vscroll: Float) : InjectionCommand()
    data class Text(val text: String) : InjectionCommand()
    data class DeviceControl(val action: Int) : InjectionCommand()

    fun writeTo(out: DataOutput) {
        when (this) {
            is Touch -> {
                out.writeByte(TYPE_TOUCH)
                out.writeInt(action)
                out.writeFloat(x)
                out.writeFloat(y)
            }
            is Key -> {
                out.writeByte(TYPE_KEY)
                out.writeInt(keycode)
                out.writeInt(action)
                out.writeInt(modifiers)
                val charBytes = character?.toByteArray(Charsets.UTF_8)
                out.writeInt(charBytes?.size ?: 0)
                if (charBytes != null) out.write(charBytes)
            }
            is Scroll -> {
                out.writeByte(TYPE_SCROLL)
                out.writeFloat(hscroll)
                out.writeFloat(vscroll)
            }
            is Text -> {
                out.writeByte(TYPE_TEXT)
                val bytes = text.toByteArray(Charsets.UTF_8)
                out.writeInt(bytes.size)
                out.write(bytes)
            }
            is DeviceControl -> {
                out.writeByte(TYPE_DEVICE_CONTROL)
                out.writeInt(action)
            }
        }
    }

    companion object {
        private const val TYPE_TOUCH = 0
        private const val TYPE_KEY = 1
        private const val TYPE_SCROLL = 2
        private const val TYPE_TEXT = 3
        private const val TYPE_DEVICE_CONTROL = 4

        fun readFrom(input: DataInput): InjectionCommand {
            return when (val type = input.readUnsignedByte()) {
                TYPE_TOUCH -> Touch(input.readInt(), input.readFloat(), input.readFloat())
                TYPE_KEY -> {
                    val keycode = input.readInt()
                    val action = input.readInt()
                    val modifiers = input.readInt()
                    if (keycode <= 0 || action !in 0..1 || !isValidKeyModifierState(modifiers)) {
                        throw IOException("invalid key command")
                    }
                    val charLen = input.readInt()
                    val character = when {
                        charLen == 0 -> null
                        charLen in 1..4 -> {
                            val bytes = ByteArray(charLen)
                            input.readFully(bytes)
                            decodeSingleCodePoint(bytes, 0, charLen)
                                ?: throw IOException("invalid key character")
                        }
                        else -> throw IOException("invalid key character length: $charLen")
                    }
                    Key(keycode, action, character, modifiers)
                }
                TYPE_SCROLL -> Scroll(input.readFloat(), input.readFloat())
                TYPE_TEXT -> {
                    val len = input.readInt()
                    // Reject the claimed length before allocating its payload.
                    if (len <= 0 || len > TEXT_INPUT_MAX_BYTES) {
                        throw IOException("invalid text length: $len")
                    }
                    val bytes = ByteArray(len)
                    input.readFully(bytes)
                    val text = strictUtf8(bytes, 0, len)
                        ?: throw IOException("text is not UTF-8")
                    if (text.isEmpty()) throw IOException("empty text")
                    Text(text)
                }
                TYPE_DEVICE_CONTROL -> {
                    val action = input.readInt()
                    if (action !in 0..DEVICE_CONTROL_ACTION_COUNT - 1) {
                        throw IOException("invalid device control action: $action")
                    }
                    DeviceControl(action)
                }
                else -> throw IOException("unknown injector command type: $type")
            }
        }
    }
}

/** Decode a 32-byte hex token from the desktop launch extras; null = invalid. */
internal fun decodeInjectorToken(hex: String): ByteArray? {
    if (hex.length != INJECTOR_TOKEN_LEN * 2) return null
    val out = ByteArray(INJECTOR_TOKEN_LEN)
    for (i in out.indices) {
        val hi = Character.digit(hex[i * 2], 16)
        val lo = Character.digit(hex[i * 2 + 1], 16)
        if (hi < 0 || lo < 0) return null
        out[i] = ((hi shl 4) or lo).toByte()
    }
    return out
}

internal fun isInjectorTokenValid(expected: ByteArray, provided: ByteArray): Boolean =
    expected.size == INJECTOR_TOKEN_LEN &&
        provided.size == INJECTOR_TOKEN_LEN &&
        MessageDigest.isEqual(expected, provided)

/**
 * Parse a decrypted ControlEvent bincode payload (variants 0..2, Text
 * variant 6, and DeviceControl variant 7). USB dispatch handles variants 3
 * (rotate no-op), 4 (rekey) and 5 (clipboard) separately; the LAN control
 * path rejects those as non-injector events. Offsets follow the frozen Rust
 * bincode layout: [4B LE variant][variant fields...].
 *
 * Fail-closed bounds: exact canonical lengths, enum ranges, modifier bits, and
 * finite coordinates/scroll values are required. Truncated, oversized, or
 * trailing bytes are rejected before any command reaches the injector; text
 * lengths are capped before decoding/allocating the string.
 */
internal fun parseInjectionCommand(data: ByteArray): InjectionCommand? {
    if (data.size < 4) return null
    val buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
    return when (buf.int) {
        0 -> { // Touch: pointer_id(4), action(4), x/y/pressure(12), timestamp(8) = 32
            if (data.size != 32) return null
            buf.position(4)
            val pointerId = buf.int
            val action = buf.int
            val x = buf.float
            val y = buf.float
            val pressure = buf.float
            buf.long // timestamp
            if (pointerId < 0 || action !in 0..3) return null
            if (!x.isFinite() || !y.isFinite() || !pressure.isFinite()) return null
            if (x < 0f || y < 0f || pressure !in 0f..1f) return null
            InjectionCommand.Touch(action, x, y)
        }
        1 -> { // Key: keycode(4), action(4), Option<char>, modifiers(4), timestamp(8)
            if (data.size !in 25..29) return null
            buf.position(4)
            val keycode = buf.int
            val action = buf.int
            val hasChar = buf.get().toInt() and 0xff
            var charWidth = 0
            val character = when (hasChar) {
                0 -> null
                1 -> {
                    if (buf.remaining() < 5) return null
                    val width = utf8CharWidth(data[buf.position()].toInt() and 0xff) ?: return null
                    if (buf.remaining() < width + 12) return null
                    val decoded = decodeSingleCodePoint(data, buf.position(), width) ?: return null
                    charWidth = width
                    decoded
                }
                else -> return null
            }
            if (data.size != 25 + charWidth) return null
            buf.position(13 + charWidth)
            val modifiers = buf.int
            buf.long // timestamp
            if (keycode <= 0 || action !in 0..1) return null
            if (!isValidKeyModifierState(modifiers)) return null
            InjectionCommand.Key(keycode, action, character, modifiers)
        }
        2 -> { // Scroll: hscroll(4), vscroll(4), timestamp(8) = 20
            if (data.size != 20) return null
            buf.position(4)
            val hscroll = buf.float
            val vscroll = buf.float
            buf.long // timestamp
            if (!hscroll.isFinite() || !vscroll.isFinite()) return null
            InjectionCommand.Scroll(hscroll, vscroll)
        }
        6 -> { // Text: u64 byte length + strict UTF-8 bytes, 1..=TEXT_INPUT_MAX_BYTES
            if (data.size < 12) return null
            buf.position(4)
            val len = buf.long
            if (len <= 0 || len > TEXT_INPUT_MAX_BYTES.toLong()) return null
            if (data.size.toLong() != 12L + len) return null
            val text = strictUtf8(data, 12, len.toInt()) ?: return null
            if (text.isEmpty()) return null
            InjectionCommand.Text(text)
        }
        7 -> { // DeviceControl: action(4), timestamp(8) = 16
            if (data.size != 16) return null
            buf.position(4)
            val action = buf.int
            buf.long // timestamp
            if (action !in 0..DEVICE_CONTROL_ACTION_COUNT - 1) return null
            InjectionCommand.DeviceControl(action)
        }
        else -> null
    }
}

internal const val DEVICE_CONTROL_SCREEN_OFF = 0
internal const val DEVICE_CONTROL_STAY_AWAKE_ON = 1
internal const val DEVICE_CONTROL_STAY_AWAKE_OFF = 2
internal const val DEVICE_CONTROL_POWER = 3
internal const val DEVICE_CONTROL_VOLUME_UP = 4
internal const val DEVICE_CONTROL_VOLUME_DOWN = 5
internal const val DEVICE_CONTROL_ACTION_COUNT = 6

/** Android keycode for hardware key actions; null for screen/stay-awake actions. */
internal fun deviceControlKeycode(action: Int): Int? = when (action) {
    DEVICE_CONTROL_POWER -> 26
    DEVICE_CONTROL_VOLUME_UP -> 24
    DEVICE_CONTROL_VOLUME_DOWN -> 25
    else -> null
}

private fun utf8CharWidth(lead: Int): Int? = when (lead) {
    in 0x00..0x7f -> 1
    in 0xc2..0xdf -> 2
    in 0xe0..0xef -> 3
    in 0xf0..0xf4 -> 4
    else -> null
}

private fun decodeSingleCodePoint(data: ByteArray, offset: Int, width: Int): String? {
    val decoded = strictUtf8(data, offset, width) ?: return null
    return decoded.takeIf { it.codePointCount(0, it.length) == 1 }
}
