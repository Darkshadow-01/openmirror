package com.openmirror.server

import java.io.DataInput
import java.io.DataOutput
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.security.MessageDigest

/** Per-deploy loopback IPC token between the app and the shell-UID injector. */
internal const val INJECTOR_TOKEN_LEN = 32

/**
 * One normalized input command sent from the trusted app process to the
 * shell-UID injector helper over their authenticated loopback connection.
 */
internal sealed class InjectionCommand {
    data class Touch(val action: Int, val x: Float, val y: Float) : InjectionCommand()
    data class Key(val keycode: Int, val action: Int) : InjectionCommand()
    data class Scroll(val hscroll: Float, val vscroll: Float) : InjectionCommand()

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
            }
            is Scroll -> {
                out.writeByte(TYPE_SCROLL)
                out.writeFloat(hscroll)
                out.writeFloat(vscroll)
            }
        }
    }

    companion object {
        private const val TYPE_TOUCH = 0
        private const val TYPE_KEY = 1
        private const val TYPE_SCROLL = 2

        fun readFrom(input: DataInput): InjectionCommand {
            return when (val type = input.readUnsignedByte()) {
                TYPE_TOUCH -> Touch(input.readInt(), input.readFloat(), input.readFloat())
                TYPE_KEY -> Key(input.readInt(), input.readInt())
                TYPE_SCROLL -> Scroll(input.readFloat(), input.readFloat())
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
 * Parse a decrypted ControlEvent bincode payload (variants 0..2). USB
 * dispatch handles variants 3 (rotate no-op), 4 (rekey) and 5 (clipboard)
 * separately; the LAN control path rejects them as non-injector events.
 * Offsets follow the frozen Rust bincode layout: [4B LE variant][variant fields...].
 *
 * Fail-closed bounds: exact canonical lengths, enum ranges, and finite
 * coordinates/scroll values are required. Truncated, oversized, or trailing
 * bytes are rejected before any command reaches the injector.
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
            val charWidth = when (hasChar) {
                0 -> 0
                1 -> {
                    if (buf.remaining() < 5) return null
                    val width = utf8CharWidth(data[buf.position()].toInt() and 0xff) ?: return null
                    if (buf.remaining() < width + 12) return null
                    if (!isSingleUtf8Char(data, buf.position(), width)) return null
                    width
                }
                else -> return null
            }
            if (data.size != 25 + charWidth) return null
            buf.position(13 + charWidth)
            buf.int // modifiers
            buf.long // timestamp
            if (keycode <= 0 || action !in 0..1) return null
            InjectionCommand.Key(keycode, action)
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
        else -> null
    }
}

private fun utf8CharWidth(lead: Int): Int? = when (lead) {
    in 0x00..0x7f -> 1
    in 0xc2..0xdf -> 2
    in 0xe0..0xef -> 3
    in 0xf0..0xf4 -> 4
    else -> null
}

private fun isSingleUtf8Char(data: ByteArray, offset: Int, width: Int): Boolean {
    val decoded = try {
        Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(data, offset, width))
            .toString()
    } catch (_: CharacterCodingException) {
        return false
    }
    return decoded.codePointCount(0, decoded.length) == 1
}
