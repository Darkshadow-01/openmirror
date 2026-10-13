package com.openmirror.companion

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * F4② — companion control-path replay window semantics (the same window
 * landing in server-apk in parallel; both APKs consume one ordered control
 * stream carrying control 0x03 + G1 session-info 0x05 from a single
 * desktop-side `control_seq` counter — crates/core/src/transport/quic.rs):
 *
 *  (a) epoch < lastEpoch is rejected — the window never regresses;
 *  (b) within an epoch, seq <= lastSeq is rejected;
 *  (c) only advance() after a successful AEAD open moves the window;
 *  (d) reset() on a new handshake (epoch restarts at 0, fresh keypair).
 */
class ControlReplayWindowTest {

    @Test
    fun firstFramesOfAFreshSessionAreAccepted() {
        val w = ControlReplayWindow()
        assertTrue("epoch 0 seq 0 must be accepted", w.accepts(0, 0))
        // (c): accepts() alone must not move the window — seq 1 still passes.
        assertTrue(w.accepts(0, 1))
    }

    @Test
    fun sameEpochReplaysAndOlderSeqsAreRejected() {
        val w = ControlReplayWindow()
        assertTrue(w.accepts(0, 5))
        w.advance(0, 5)
        assertFalse("same seq replay must be rejected", w.accepts(0, 5))
        assertFalse("older seq replay must be rejected", w.accepts(0, 4))
        assertTrue("next seq must be accepted", w.accepts(0, 6))
    }

    @Test
    fun windowNeverRegressesAcrossEpochs() {
        val w = ControlReplayWindow()
        w.advance(1, 3)
        // (a): an old-epoch frame after a rekey must not be accepted even
        // with a huge seq — the window never regresses.
        assertFalse("epoch < lastEpoch must be rejected", w.accepts(0, 999_999))
        assertFalse("same epoch, stale seq", w.accepts(1, 3))
        assertTrue("same epoch, fresh seq", w.accepts(1, 4))
        assertTrue("newer epoch accepted regardless of seq", w.accepts(2, 0))
    }

    @Test
    fun checkingAloneNeverAdvancesTheWindow() {
        // (c): a forged frame that passes the check but fails AEAD verify must
        // not move the watermark — otherwise a huge-seq forgery would freeze
        // all legitimate control for the session.
        val w = ControlReplayWindow()
        assertTrue(w.accepts(0, 100_000)) // attacker's seq; AEAD will fail
        assertTrue("forged seq must not freeze the window", w.accepts(0, 2))
        w.advance(0, 2) // only the authenticated frame advances
        assertFalse(w.accepts(0, 2))
        assertTrue(w.accepts(0, 3))
    }

    @Test
    fun resetClearsWatermarkForFreshHandshake() {
        // (d): session 1 ran to (epoch 0, seq 500); a new handshake restarts
        // epoch 0 with low seqs — without reset the whole new session would
        // be rejected as replay.
        val w = ControlReplayWindow()
        w.advance(0, 500)
        assertFalse(w.accepts(0, 1))
        w.reset()
        assertTrue("new session's early frame must be accepted", w.accepts(0, 1))
        assertTrue(w.accepts(0, 0))
    }
}
