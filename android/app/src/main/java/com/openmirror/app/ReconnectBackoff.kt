package com.openmirror.app

/** Bounded exponential reconnect backoff with capped 0..=20% jitter. */
class ReconnectBackoff(
    private val initialMs: Long = 500L,
    private val maxMs: Long = 30_000L,
    private val jitterPercent: () -> Int = { kotlin.random.Random.nextInt(JITTER_MAX_PERCENT + 1) },
) {
    private var attempt = 0

    val attempts: Int
        get() = attempt

    fun reset() {
        attempt = 0
    }

    fun nextDelayMs(): Long {
        val shift = attempt.coerceAtMost(30)
        val multiplier = 1L shl shift
        val base = (initialMs.coerceAtLeast(1L)).let { initial ->
            if (initial > maxMs / multiplier) maxMs else initial * multiplier
        }.coerceAtMost(maxMs)
        val jitter = jitterPercent().coerceIn(0, JITTER_MAX_PERCENT).toLong()
        attempt++
        return (base + base * jitter / 100).coerceAtMost(maxMs)
    }

    companion object {
        const val JITTER_MAX_PERCENT = 20
    }
}
