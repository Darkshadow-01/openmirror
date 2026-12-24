package com.openmirror.server

// Phase 3 (#70/#84) device-side ABR target follower. The desktop owns the rate
// policy (crates/core/src/audio/abr.rs); the device only validates each
// FRAME_TYPE_ABR_FEEDBACK frame and applies the desktop's target clamped to
// the configured ceiling, with no local reduction or increase logic.

internal const val ABR_START_KBPS: Int = 16_000

/**
 * Bounded 1–25 Mbps video target applied from validated `FRAME_TYPE_ABR_FEEDBACK`
 * frames to the dedicated LAN video encoder. Out-of-range or replayed feedback
 * fails closed without touching the current rate. [apply] receives every
 * accepted target so the LAN encoder can call
 * `MediaCodec.setParameters(PARAMETER_KEY_VIDEO_BITRATE)`.
 */
internal class AbrRateController(
    maxKbps: Int = ABR_MAX_BITRATE_KBPS,
    private val apply: (Int) -> Unit = {},
) {
    @Volatile
    private var ceilingKbps: Int =
        maxKbps.coerceIn(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS)
    private var lastSeq: Long = -1L

    val maxKbps: Int
        get() = ceilingKbps

    @Volatile
    var targetKbps: Int = ABR_START_KBPS.coerceAtMost(ceilingKbps)
        private set

    /** Update the persisted LAN bitrate ceiling and resync the encoder. */
    @Synchronized
    fun setMaxKbps(maxKbps: Int) {
        ceilingKbps = maxKbps.coerceIn(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS)
        targetKbps = targetKbps.coerceIn(ABR_MIN_BITRATE_KBPS, ceilingKbps)
        apply(targetKbps)
    }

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
        apply(targetKbps)
        return true
    }

    /** Fresh LAN session: clear replay state and restore the default target. */
    @Synchronized
    fun reset() {
        lastSeq = -1L
        targetKbps = ABR_START_KBPS.coerceAtMost(ceilingKbps)
        apply(targetKbps)
    }
}
