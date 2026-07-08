package com.openmirror.server

import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Phase 2 wire format (29-byte header + H.264 data):
 *   4B LE total_len + 4B LE seq + 8B LE timestamp_us +
 *   4B LE width + 4B LE height + 1B keyframe +
 *   4B LE nal_len + NAL data
 *
 * total_len includes the entire frame including this header.
 */
object FrameFramer {

    private const val HEADER_SIZE = 29

    fun writeFrame(
        out: OutputStream,
        seq: Long,
        timestampUs: Long,
        width: Int,
        height: Int,
        isKeyframe: Boolean,
        nalData: ByteArray,
    ) {
        val totalLen = HEADER_SIZE + nalData.size
        val buf = ByteBuffer.allocate(totalLen).apply {
            order(ByteOrder.LITTLE_ENDIAN)
            putInt(totalLen)
            putInt(seq.toInt())
            putLong(timestampUs)
            putInt(width)
            putInt(height)
            put(if (isKeyframe) 1 else 0)
            putInt(nalData.size)
            put(nalData)
        }
        out.write(buf.array())
        out.flush()
    }
}
