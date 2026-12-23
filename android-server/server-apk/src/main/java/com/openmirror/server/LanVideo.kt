package com.openmirror.server

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Phase 2 LAN video sender (#80): bincode-compatible `QuicVideoFrame`
 * (Rust `transport::quic::QuicVideoFrame`) for encrypted stream `1`.
 *
 * Pure JVM so bounds/framing are unit-tested against an independent receiver.
 */
internal const val FRAME_TYPE_VIDEO: Int = 0x02
internal const val VIDEO_CODEC_H264: Int = 0

// bincode QuicVideoFrame header: seq, timestamp_us, codec, is_keyframe,
// width, height, data length = 34 bytes before the NAL payload.
internal const val LAN_VIDEO_FIXED_BYTES: Int = 34
private const val LAN_ENVELOPE_OVERHEAD_BYTES: Int = 24 + 16

// Max encrypted video payload and NAL bytes that still fit the 4 MiB frame cap.
internal const val LAN_VIDEO_MAX_PAYLOAD_BYTES: Int =
    LAN_MAX_FRAME_BYTES - LAN_ENVELOPE_OVERHEAD_BYTES
internal const val LAN_VIDEO_MAX_DATA_BYTES: Int =
    LAN_VIDEO_MAX_PAYLOAD_BYTES - LAN_VIDEO_FIXED_BYTES

internal data class QuicVideoFrame(
    val seq: Long,
    val timestampUs: Long,
    val codec: Int,
    val isKeyframe: Boolean,
    val width: Int,
    val height: Int,
    val data: ByteArray,
)

internal fun validLanVideoFrame(frame: QuicVideoFrame): Boolean =
    frame.seq >= 0 &&
        frame.timestampUs >= 0 &&
        frame.codec == VIDEO_CODEC_H264 &&
        frame.width > 0 &&
        frame.height > 0 &&
        frame.data.isNotEmpty() &&
        frame.data.size <= LAN_VIDEO_MAX_DATA_BYTES

internal fun encodeLanVideoFrame(frame: QuicVideoFrame): ByteArray? {
    if (!validLanVideoFrame(frame)) return null
    return ByteBuffer.allocate(LAN_VIDEO_FIXED_BYTES + frame.data.size)
        .order(ByteOrder.LITTLE_ENDIAN)
        .putLong(frame.seq)
        .putLong(frame.timestampUs)
        .put(frame.codec.toByte())
        .put(if (frame.isKeyframe) 1 else 0)
        .putInt(frame.width)
        .putInt(frame.height)
        .putLong(frame.data.size.toLong())
        .put(frame.data)
        .array()
}

/**
 * Bounded non-blocking handoff from the shared H.264 encoder thread to a
 * dedicated LAN video writer thread, so a slow/absent desktop never blocks USB.
 */
internal class LanVideoPump(
    capacity: Int = LAN_VIDEO_QUEUE_CAPACITY,
    private val send: (QuicVideoFrame) -> Boolean,
) {
    private val queue = ArrayBlockingQueue<QuicVideoFrame>(capacity)
    private val running = AtomicBoolean(false)
    private var thread: Thread? = null

    fun start() {
        if (!running.compareAndSet(false, true)) return
        thread = Thread({
            while (running.get()) {
                val frame = try {
                    queue.take()
                } catch (_: InterruptedException) {
                    break
                }
                if (!running.get()) break
                try {
                    send(frame)
                } catch (_: Exception) {
                }
            }
        }, "lan-video-pump").apply {
            isDaemon = true
            start()
        }
    }

    fun offer(frame: QuicVideoFrame): Boolean {
        if (!running.get()) return false
        // shortcut: full queue drops newest frame until desktop catches up;
        // waits for next keyframe (<=500ms from encoder). Upgrade to
        // keyframe-aware backpressure if LAN latency requires it.
        return queue.offer(frame)
    }

    fun stop() {
        if (!running.compareAndSet(true, false)) return
        queue.clear()
        thread?.interrupt()
        thread = null
    }

    private companion object {
        // ~66 ms at 60 fps; bounds memory while keeping the encoder non-blocking.
        const val LAN_VIDEO_QUEUE_CAPACITY = 4
    }
}
