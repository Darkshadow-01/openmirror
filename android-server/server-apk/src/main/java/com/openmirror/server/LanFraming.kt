package com.openmirror.server

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Phase 2e QUIC stream framing (PHASE_2 §3).
 *
 * Every peer-initiated bidirectional stream starts with one `LanChannel` byte,
 * then carries a sequence of `[4B LE length][envelope]` frames. Inside the
 * envelope, encrypted channels use the same
 * `[4B frame_type][4B epoch][8B seq][4B stream_id][4B ct_len][ct][16B tag]`
 * layout as Rust `build_control_frame` / [parseControlWire], with the channel
 * id as `stream_id` (the Rust STREAM_ID_* table values match [LanChannel]).
 *
 * Pure JVM so framing is unit-tested.
 */
internal object LanChannel {
    const val HANDSHAKE: Int = 0
    const val VIDEO: Int = 1
    const val AUDIO: Int = 2
    const val CONTROL: Int = 3
    const val CLIPBOARD: Int = 4
    const val NOTIFICATIONS: Int = 5
    const val FILE_TRANSFER: Int = 6
    const val COUNT: Int = 7

    fun isValid(channel: Int): Boolean = channel in 0 until COUNT
}

/** Largest stream frame accepted (file chunk 256 KiB + envelope). */
internal const val LAN_MAX_FRAME_BYTES: Int = 4 * 1024 * 1024

internal fun writeLanFrame(out: OutputStream, payload: ByteArray): Boolean {
    if (payload.isEmpty() || payload.size > LAN_MAX_FRAME_BYTES) return false
    return try {
        out.write(
            ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(payload.size).array()
        )
        out.write(payload)
        out.flush()
        true
    } catch (_: IOException) {
        false
    }
}

internal fun readLanFrame(input: InputStream): ByteArray? {
    val lenBytes = readLanExact(input, 4) ?: return null
    val len = ByteBuffer.wrap(lenBytes).order(ByteOrder.LITTLE_ENDIAN).int
    if (len < 1 || len > LAN_MAX_FRAME_BYTES) return null
    return readLanExact(input, len)
}

private fun readLanExact(input: InputStream, n: Int): ByteArray? {
    val buf = ByteArray(n)
    var offset = 0
    while (offset < n) {
        val read = try {
            input.read(buf, offset, n - offset)
        } catch (_: IOException) {
            return null
        }
        if (read < 0) return null
        offset += read
    }
    return buf
}
