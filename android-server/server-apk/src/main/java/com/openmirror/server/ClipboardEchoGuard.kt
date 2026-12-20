package com.openmirror.server

import java.security.MessageDigest

/**
 * Phase 2e clipboard echo-loop guard (PHASE_2 §4).
 *
 * Both directions record `SHA-256(utf8(payload))` in a single volatile slot;
 * an incoming payload equal to the last seen hash is an echo and is dropped
 * without re-broadcast. History is RAM only — nothing is persisted.
 *
 * Pure JVM so the loop guard is unit-tested.
 */
internal class ClipboardEchoGuard {
    private var lastHash: ByteArray? = null

    /** True when [text] is new and should be sent; records it as the last hash. */
    @Synchronized
    fun shouldSend(text: String): Boolean = accept(text.toByteArray(Charsets.UTF_8))

    /** True when an incoming [text] is new and should be surfaced; drops echoes. */
    @Synchronized
    fun acceptRemote(text: String): Boolean = accept(text.toByteArray(Charsets.UTF_8))

    @Synchronized
    fun reset() {
        lastHash = null
    }

    private fun accept(payload: ByteArray): Boolean {
        val hash = MessageDigest.getInstance("SHA-256").digest(payload)
        if (lastHash?.contentEquals(hash) == true) return false
        lastHash = hash
        return true
    }
}
