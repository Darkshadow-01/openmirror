package com.openmirror.protocol

// Monotonic per-(epoch, stream) sequence guard: rejects replays and rollbacks.
class ReplayGuard {
    private val lastSeq = HashMap<Pair<Int, Int>, ULong>()

    fun check(seq: ULong, streamId: Int, epoch: Int): Boolean {
        if (seq == 0uL) return false
        val key = epoch to streamId
        val last = lastSeq[key]
        if (last != null && seq <= last) return false
        lastSeq[key] = seq
        return true
    }

    fun lastSeq(streamId: Int, epoch: Int = 0): ULong = lastSeq[epoch to streamId] ?: 0uL

    fun reset() {
        lastSeq.clear()
    }
}
