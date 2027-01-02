package com.openmirror.protocol

// OpenMirror wire v1: [4B LE payload_len][1B frame kind][payload]
const val MAX_FRAME_SIZE: Int = 16 * 1024 * 1024
const val LENGTH_PREFIX_SIZE: Int = 4
const val TRUST_REVOKE_VERSION: Int = 1

enum class FrameKind(val code: Int) {
    PAIRING(0x01),
    VIDEO(0x02),
    CONTROL(0x03),
    CONTROL_ACK(0x04),
    HEARTBEAT(0x05),
    HANDSHAKE(0x06),
    CAPABILITY(0x07),
    VIDEO_FEEDBACK(0x08),
    TRUST_REVOKE(0x09),
    NOTIFICATION(0x0A);

    companion object {
        fun fromCode(code: Int): FrameKind =
            entries.firstOrNull { it.code == code }
                ?: throw ProtocolException("serialization failed: invalid frame type: $code")
    }
}

class Frame(val kind: FrameKind, payload: ByteArray) {
    val payload: ByteArray = payload.copyOf()

    override fun equals(other: Any?): Boolean =
        other is Frame && kind == other.kind && payload.contentEquals(other.payload)

    override fun hashCode(): Int = 31 * kind.hashCode() + payload.contentHashCode()

    override fun toString(): String = "Frame($kind, ${payload.size} bytes)"
}

fun encodeFrame(frame: Frame): ByteArray {
    if (frame.payload.size > MAX_FRAME_SIZE) {
        throw ProtocolException("frame too large: ${frame.payload.size} bytes")
    }
    val out = ByteArray(LENGTH_PREFIX_SIZE + 1 + frame.payload.size)
    val len = frame.payload.size
    out[0] = (len and 0xFF).toByte()
    out[1] = ((len ushr 8) and 0xFF).toByte()
    out[2] = ((len ushr 16) and 0xFF).toByte()
    out[3] = ((len ushr 24) and 0xFF).toByte()
    out[4] = frame.kind.code.toByte()
    frame.payload.copyInto(out, 5)
    return out
}

class FrameDecoder {
    private var buffer = ByteArray(0)

    fun feed(data: ByteArray) {
        if (data.isEmpty()) return
        buffer += data
    }

    fun tryDecode(): Frame? {
        if (buffer.size < LENGTH_PREFIX_SIZE) return null
        val payloadLen = (buffer[0].toLong() and 0xFF) or
            ((buffer[1].toLong() and 0xFF) shl 8) or
            ((buffer[2].toLong() and 0xFF) shl 16) or
            ((buffer[3].toLong() and 0xFF) shl 24)
        if (payloadLen > MAX_FRAME_SIZE) {
            throw ProtocolException("frame too large: $payloadLen bytes")
        }
        val total = LENGTH_PREFIX_SIZE + 1 + payloadLen.toInt()
        if (buffer.size < total) return null
        val kind = FrameKind.fromCode(buffer[LENGTH_PREFIX_SIZE].toInt() and 0xFF)
        val payload = buffer.copyOfRange(LENGTH_PREFIX_SIZE + 1, total)
        buffer = buffer.copyOfRange(total, buffer.size)
        return Frame(kind, payload)
    }
}

enum class TouchAction { DOWN, UP, MOVE, CANCEL }
enum class KeyAction { DOWN, UP }
enum class NavAction { HOME, BACK, RECENTS, NOTIFICATIONS, QUICK_SETTINGS, LOCK }

data class TouchEvent(
    val pointerId: Int,
    val action: TouchAction,
    val x: Float,
    val y: Float,
)

data class KeyEvent(
    val keycode: Int,
    val action: KeyAction,
    val character: String?,
    val modifiers: Int,
)

data class ScrollEvent(
    val x: Float,
    val y: Float,
    val dx: Float,
    val dy: Float,
)

sealed class ControlEvent {
    data class Touch(val event: TouchEvent) : ControlEvent()
    data class Key(val event: KeyEvent) : ControlEvent()
    data class Scroll(val event: ScrollEvent) : ControlEvent()
    data class Nav(val action: NavAction) : ControlEvent()
    data class Rotate(val degrees: Int) : ControlEvent()
    data object VolumeUp : ControlEvent()
    data object VolumeDown : ControlEvent()
}

internal class ByteWriter {
    private val out = ArrayList<Byte>()

    fun u8(value: Int) { out.add(value.toByte()) }
    fun u16le(value: Int) {
        out.add((value and 0xFF).toByte())
        out.add(((value ushr 8) and 0xFF).toByte())
    }
    fun i32le(value: Int) {
        for (i in 0 until 4) out.add(((value ushr (i * 8)) and 0xFF).toByte())
    }
    fun u32le(value: Int) = i32le(value)
    fun i64le(value: Long) {
        for (i in 0 until 8) out.add(((value ushr (i * 8)) and 0xFF).toByte())
    }
    fun u64le(value: Long) = i64le(value)
    fun f32le(value: Float) = i32le(java.lang.Float.floatToRawIntBits(value))
    fun bytes(value: ByteArray) { value.forEach { out.add(it) } }
    fun toByteArray(): ByteArray = out.toByteArray()
}

internal class ByteReader(private val data: ByteArray) {
    private var pos = 0

    val remaining: Int get() = data.size - pos

    private fun require(n: Int) {
        if (pos + n > data.size) throw ProtocolException("serialization failed: unexpected end of input")
    }
    fun u8(): Int {
        require(1)
        return data[pos++].toInt() and 0xFF
    }
    fun u16le(): Int {
        require(2)
        val value = (data[pos].toInt() and 0xFF) or ((data[pos + 1].toInt() and 0xFF) shl 8)
        pos += 2
        return value
    }
    fun i32le(): Int {
        require(4)
        var value = 0
        for (i in 0 until 4) value = value or ((data[pos + i].toInt() and 0xFF) shl (i * 8))
        pos += 4
        return value
    }
    fun u32le(): Int = i32le()
    fun i64le(): Long {
        require(8)
        var value = 0L
        for (i in 0 until 8) value = value or ((data[pos + i].toLong() and 0xFFL) shl (i * 8))
        pos += 8
        return value
    }
    fun u64le(): Long = i64le()
    fun f32le(): Float = java.lang.Float.intBitsToFloat(i32le())
    fun bytes(n: Int): ByteArray {
        require(n)
        val out = data.copyOfRange(pos, pos + n)
        pos += n
        return out
    }

    fun utf8Char(): String {
        require(1)
        val first = data[pos].toInt() and 0xFF
        val len = when {
            first < 0x80 -> 1
            first in 0xC2..0xDF -> 2
            first in 0xE0..0xEF -> 3
            first in 0xF0..0xF4 -> 4
            else -> throw ProtocolException("serialization failed: invalid utf-8 character")
        }
        require(len)
        val raw = data.copyOfRange(pos, pos + len)
        pos += len
        val text = try {
            raw.toString(Charsets.UTF_8)
        } catch (e: Exception) {
            throw ProtocolException("serialization failed: invalid utf-8 character", e)
        }
        if (text.codePointCount(0, text.length) != 1 ||
            (text.length == 1 && Character.isSurrogate(text[0]))
        ) {
            throw ProtocolException("serialization failed: invalid utf-8 character")
        }
        return text
    }
}

fun encodeTrustRevoke(): ByteArray = byteArrayOf(TRUST_REVOKE_VERSION.toByte())

fun decodeTrustRevoke(payload: ByteArray) {
    when {
        payload.size == 1 && (payload[0].toInt() and 0xFF) == TRUST_REVOKE_VERSION -> Unit
        payload.size == 1 -> throw ProtocolException(
            "unsupported protocol version: ${payload[0].toInt() and 0xFF}",
        )
        else -> throw ProtocolException("malformed frame: invalid trust revoke payload")
    }
}

fun encodeControl(event: ControlEvent): ByteArray {
    val w = ByteWriter()
    when (event) {
        is ControlEvent.Touch -> {
            w.u32le(0)
            w.i32le(event.event.pointerId)
            w.u32le(event.event.action.ordinal)
            w.f32le(event.event.x)
            w.f32le(event.event.y)
        }
        is ControlEvent.Key -> {
            w.u32le(1)
            w.u32le(event.event.keycode)
            w.u32le(event.event.action.ordinal)
            val character = event.event.character
            if (character == null) {
                w.u8(0)
            } else {
                if (character.isEmpty() || character.codePointCount(0, character.length) != 1 ||
                    (character.length == 1 && Character.isSurrogate(character[0]))
                ) {
                    throw ProtocolException("serialization failed: character must be one Unicode scalar")
                }
                w.u8(1)
                w.bytes(character.toByteArray(Charsets.UTF_8))
            }
            w.u32le(event.event.modifiers)
        }
        is ControlEvent.Scroll -> {
            w.u32le(2)
            w.f32le(event.event.x)
            w.f32le(event.event.y)
            w.f32le(event.event.dx)
            w.f32le(event.event.dy)
        }
        is ControlEvent.Nav -> {
            w.u32le(3)
            w.u32le(event.action.ordinal)
        }
        is ControlEvent.Rotate -> {
            if (event.degrees !in 0..0xFFFF) {
                throw ProtocolException("serialization failed: rotate out of u16 range")
            }
            w.u32le(4)
            w.u16le(event.degrees)
        }
        ControlEvent.VolumeUp -> w.u32le(5)
        ControlEvent.VolumeDown -> w.u32le(6)
    }
    return w.toByteArray()
}

fun decodeControl(payload: ByteArray): ControlEvent {
    val r = ByteReader(payload)
    return when (val variant = r.u32le()) {
        0 -> {
            val pointerId = r.i32le()
            val action = TouchAction.entries.getOrNull(r.u32le())
                ?: throw ProtocolException("serialization failed: invalid touch action")
            val x = r.f32le()
            val y = r.f32le()
            ControlEvent.Touch(TouchEvent(pointerId, action, x, y))
        }
        1 -> {
            val keycode = r.u32le()
            val action = KeyAction.entries.getOrNull(r.u32le())
                ?: throw ProtocolException("serialization failed: invalid key action")
            val character = when (val tag = r.u8()) {
                0 -> null
                1 -> r.utf8Char()
                else -> throw ProtocolException("serialization failed: invalid option tag $tag")
            }
            val modifiers = r.u32le()
            ControlEvent.Key(KeyEvent(keycode, action, character, modifiers))
        }
        2 -> {
            val x = r.f32le()
            val y = r.f32le()
            val dx = r.f32le()
            val dy = r.f32le()
            ControlEvent.Scroll(ScrollEvent(x, y, dx, dy))
        }
        3 -> {
            val action = NavAction.entries.getOrNull(r.u32le())
                ?: throw ProtocolException("serialization failed: invalid nav action")
            ControlEvent.Nav(action)
        }
        4 -> ControlEvent.Rotate(r.u16le())
        5 -> ControlEvent.VolumeUp
        6 -> ControlEvent.VolumeDown
        else -> throw ProtocolException("serialization failed: invalid control variant $variant")
    }
}
