package com.openmirror.app

import com.openmirror.protocol.VideoFeedback
import java.io.ByteArrayOutputStream
import kotlin.math.roundToInt

const val ENCODE_SHORT_SIDE: Int = 720
const val ENCODE_FRAME_RATE: Int = 30
const val ENCODE_BIT_RATE: Int = 2_000_000
const val MIN_ENCODE_BIT_RATE: Int = 400_000
const val MAX_ENCODE_BIT_RATE: Int = 6_000_000
const val BITRATE_RECOVERY_STEP: Int = 200_000
const val ENCODE_I_FRAME_INTERVAL_SECONDS: Int = 1

data class CaptureGeometry(
    val encodeWidth: Int,
    val encodeHeight: Int,
    val rotationQuarterTurns: Int,
)

fun captureGeometry(
    displayWidth: Int,
    displayHeight: Int,
    rotationQuarterTurns: Int,
    shortSide: Int = ENCODE_SHORT_SIDE,
): CaptureGeometry {
    require(rotationQuarterTurns in 0..3) {
        "rotation must be 0..3 quarter turns: $rotationQuarterTurns"
    }
    val (width, height) = fitEncodeSize(displayWidth, displayHeight, shortSide)
    return CaptureGeometry(width, height, rotationQuarterTurns)
}

fun needsEncoderReconfigure(current: CaptureGeometry?, next: CaptureGeometry): Boolean =
    current != next

data class BitrateDecision(
    val bitrateBps: Int,
    val requestKeyframe: Boolean,
)

/** AIMD controller: 3/4 multiplicative decrease on pressure, +200 kbps additive recovery. */
class AdaptiveBitrateController(
    startBps: Int = ENCODE_BIT_RATE,
    private val minBps: Int = MIN_ENCODE_BIT_RATE,
    private val maxBps: Int = MAX_ENCODE_BIT_RATE,
) {
    init {
        require(minBps > 0 && maxBps >= minBps) { "invalid bitrate bounds: $minBps..$maxBps" }
    }

    var bitrateBps: Int = startBps.coerceIn(minBps, maxBps)
        private set

    fun onFeedback(feedback: VideoFeedback): BitrateDecision =
        onPressure(feedback.pressure || feedback.droppedFrames > 0 || feedback.decodeErrors > 0)

    fun onPressure(pressure: Boolean): BitrateDecision {
        bitrateBps = if (pressure) {
            maxOf(minBps, bitrateBps * 3 / 4)
        } else {
            minOf(maxBps, bitrateBps + BITRATE_RECOVERY_STEP)
        }
        return BitrateDecision(bitrateBps, requestKeyframe = pressure)
    }
}

/** Scales the shorter display side to at most [shortSide], keeping aspect and even dimensions. */
fun fitEncodeSize(
    displayWidth: Int,
    displayHeight: Int,
    shortSide: Int = ENCODE_SHORT_SIDE,
): Pair<Int, Int> {
    require(displayWidth > 0 && displayHeight > 0) {
        "display dimensions must be positive: ${displayWidth}x$displayHeight"
    }
    require(shortSide >= 2) { "short side must be at least 2" }
    val shorter = minOf(displayWidth, displayHeight)
    val scale = if (shorter > shortSide) shortSide.toDouble() / shorter else 1.0
    fun even(value: Double): Int = (value.roundToInt() and 1.inv()).coerceAtLeast(2)
    return even(displayWidth * scale) to even(displayHeight * scale)
}

/**
 * Returns Annex-B H.264 bytes for a codec buffer. Already Annex-B buffers pass through;
 * AVCC 4-byte big-endian length-prefixed NALs are converted; a bare NAL gets a start code.
 */
fun normalizeAnnexB(data: ByteArray, offset: Int = 0, size: Int = data.size - offset): ByteArray {
    if (offset < 0 || size < 0 || offset + size > data.size) {
        throw IllegalArgumentException("invalid buffer slice: offset=$offset size=$size length=${data.size}")
    }
    if (size == 0) return ByteArray(0)
    val slice = data.copyOfRange(offset, offset + size)
    if (hasStartCode(slice, 0)) return slice

    if (slice.size >= 4) {
        var pos = 0
        var count = 0
        val out = ByteArrayOutputStream(slice.size + 16)
        var avcc = true
        while (pos < slice.size) {
            if (pos + 4 > slice.size) {
                avcc = false
                break
            }
            val length = ((slice[pos].toInt() and 0xFF) shl 24) or
                ((slice[pos + 1].toInt() and 0xFF) shl 16) or
                ((slice[pos + 2].toInt() and 0xFF) shl 8) or
                (slice[pos + 3].toInt() and 0xFF)
            if (length <= 0 || length > slice.size - pos - 4) {
                avcc = false
                break
            }
            out.write(0)
            out.write(0)
            out.write(0)
            out.write(1)
            out.write(slice, pos + 4, length)
            pos += 4 + length
            count++
        }
        if (avcc && count > 0 && pos == slice.size) return out.toByteArray()
    }

    val out = ByteArray(4 + slice.size)
    out[3] = 1
    slice.copyInto(out, 4)
    return out
}

/** Joins SPS/PPS codec config buffers into Annex-B form. */
fun mergeCodecConfig(vararg parts: ByteArray?): ByteArray {
    val out = ByteArrayOutputStream()
    for (part in parts) {
        if (part == null || part.isEmpty()) continue
        out.write(normalizeAnnexB(part))
    }
    return out.toByteArray()
}

/** True when Annex-B bytes contain an IDR slice (NAL type 5). */
fun containsIdrFrame(annexB: ByteArray): Boolean {
    var i = 0
    while (i + 3 <= annexB.size) {
        val startCodeLength = when {
            i + 4 <= annexB.size &&
                annexB[i].toInt() == 0 &&
                annexB[i + 1].toInt() == 0 &&
                annexB[i + 2].toInt() == 0 &&
                annexB[i + 3].toInt() == 1 -> 4
            annexB[i].toInt() == 0 &&
                annexB[i + 1].toInt() == 0 &&
                annexB[i + 2].toInt() == 1 -> 3
            else -> 0
        }
        if (startCodeLength == 0) {
            i++
            continue
        }
        val header = i + startCodeLength
        if (header < annexB.size && (annexB[header].toInt() and 0x1F) == 5) return true
        i = header
    }
    return false
}

private fun hasStartCode(data: ByteArray, index: Int): Boolean =
    (index + 4 <= data.size &&
        data[index].toInt() == 0 &&
        data[index + 1].toInt() == 0 &&
        data[index + 2].toInt() == 0 &&
        data[index + 3].toInt() == 1) ||
        (index + 3 <= data.size &&
            data[index].toInt() == 0 &&
            data[index + 1].toInt() == 0 &&
            data[index + 2].toInt() == 1)
