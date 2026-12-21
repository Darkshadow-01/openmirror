package com.openmirror.server

// Phase 3 (#70) device-side ABR target follower. The desktop owns the rate
// policy (crates/core/src/audio/abr.rs); the device only validates each
// FRAME_TYPE_ABR_FEEDBACK frame and applies the desktop's target clamped to
// the configured ceiling, with no local reduction or increase logic.

internal const val ABR_START_KBPS: Int = 16_000

/**
 * Bounded 1–25 Mbps video target applied from validated `FRAME_TYPE_ABR_FEEDBACK`
 * frames. Out-of-range or replayed feedback fails closed without touching the
 * current rate.
 *
 * shortcut: LAN video streaming is pending, so the accepted target is tracked
 * but has no encoder actuator; add a LAN-specific encoder adapter when LAN
 * video lands (never wire this to the shared USB H264Encoder).
 */
internal class AbrRateController(
    maxKbps: Int = ABR_MAX_BITRATE_KBPS,
) {
    private val ceilingKbps: Int =
        maxKbps.coerceIn(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS)
    private val defaultKbps: Int = ABR_START_KBPS.coerceAtMost(ceilingKbps)
    private var lastSeq: Long = -1L

    @Volatile
    var targetKbps: Int = defaultKbps
        private set

    @Synchronized
    fun applyFeedback(feedback: AbrFeedback): Boolean {
        if (feedback.seq <= lastSeq) return false
        if (feedback.rttUs !in 0..ABR_MAX_RTT_US) return false
        if (feedback.decodeP50Us !in 0..ABR_MAX_DECODE_P50_US) return false
        if (feedback.targetBitrateKbps !in ABR_MIN_BITRATE_KBPS..ABR_MAX_BITRATE_KBPS) {
            return false
        }
        lastSeq = feedback.seq
        targetKbps = feedback.targetBitrateKbps.coerceIn(ABR_MIN_BITRATE_KBPS, ceilingKbps)
        return true
    }

    /** Fresh session: clear replay state and restore the default target. */
    @Synchronized
    fun reset() {
        lastSeq = -1L
        targetKbps = defaultKbps
    }
}
