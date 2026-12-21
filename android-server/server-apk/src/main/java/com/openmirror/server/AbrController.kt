package com.openmirror.server

// Phase 3 (#70) device-side ABR rate controller (mirrors Rust
// crates/core/src/audio/abr.rs thresholds). Desktop computes the target from
// its queue/decode/RTT telemetry; the device applies the bounded target to the
// video encoder and reacts fail-safe to the telemetry carried alongside it.

internal const val ABR_START_KBPS: Int = 16_000
internal const val ABR_MIN_STEP_KBPS: Int = 250
internal const val ABR_RTT_HEALTHY_US: Int = 80_000
internal const val ABR_RTT_CONGESTED_US: Int = 200_000
internal const val ABR_DECODE_HEALTHY_US: Int = 5_000
internal const val ABR_DECODE_CONGESTED_US: Int = 10_000

/**
 * Bounded 1–25 Mbps video target applied from validated `FRAME_TYPE_ABR_FEEDBACK`
 * frames. Out-of-range feedback fails closed without touching the current rate.
 * [apply] receives every accepted target so the encoder can call
 * `MediaCodec.setParameters(PARAMETER_KEY_VIDEO_BITRATE)`.
 */
internal class AbrRateController(
    maxKbps: Int = ABR_MAX_BITRATE_KBPS,
    private val apply: (Int) -> Unit = {},
) {
    private val ceilingKbps: Int =
        maxKbps.coerceIn(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS)

    @Volatile
    var targetKbps: Int = ABR_START_KBPS.coerceAtMost(ceilingKbps)
        private set

    @Synchronized
    fun applyFeedback(feedback: AbrFeedback): Boolean {
        if (feedback.rttUs !in 0..ABR_MAX_RTT_US) return false
        if (feedback.decodeP50Us !in 0..ABR_MAX_DECODE_P50_US) return false
        if (feedback.targetBitrateKbps !in ABR_MIN_BITRATE_KBPS..ABR_MAX_BITRATE_KBPS) {
            return false
        }
        val requested = feedback.targetBitrateKbps.coerceAtMost(ceilingKbps)
        val congested = feedback.rttUs > ABR_RTT_CONGESTED_US ||
            feedback.decodeP50Us > ABR_DECODE_CONGESTED_US
        val healthy = feedback.rttUs <= ABR_RTT_HEALTHY_US &&
            feedback.decodeP50Us <= ABR_DECODE_HEALTHY_US
        val next = when {
            congested -> minOf(
                requested,
                maxOf(ABR_MIN_BITRATE_KBPS, targetKbps * 3 / 4),
            )
            requested < targetKbps -> requested
            healthy && requested > targetKbps -> {
                val step = maxOf(targetKbps / 10, ABR_MIN_STEP_KBPS)
                minOf(requested, targetKbps + step)
            }
            else -> targetKbps
        }
        targetKbps = next.coerceIn(ABR_MIN_BITRATE_KBPS, ceilingKbps)
        apply(targetKbps)
        return true
    }
}
