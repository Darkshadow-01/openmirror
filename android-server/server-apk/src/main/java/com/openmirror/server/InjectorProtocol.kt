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
 * Parse a decrypted ControlEvent bincode payload (variants 0..2; variant 3
 * rotate is currently a no-op; variants 4 rekey and 5 clipboard are handled
 * in SocketServer / WireProtocol). Offsets follow the frozen Rust bincode
 * layout: [4B LE variant][variant fields...].
 */
internal fun parseInjectionCommand(data: ByteArray): InjectionCommand? {
    if (data.size < 4) return null
    val buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
    return when (buf.int) {
        0 -> { // Touch: pointer_id(4), action(4), x(4), y(4), pressure, timestamp
            if (data.size < 28) return null
            buf.position(8)
            InjectionCommand.Touch(buf.int, buf.float, buf.float)
        }
        1 -> { // Key: keycode(4), action(4), ...
            if (data.size < 12) return null
            buf.position(4)
            InjectionCommand.Key(buf.int, buf.int)
        }
        2 -> { // Scroll: hscroll(4), vscroll(4), ...
            if (data.size < 16) return null
            buf.position(4)
            InjectionCommand.Scroll(buf.float, buf.float)
        }
        else -> null
    }
}
