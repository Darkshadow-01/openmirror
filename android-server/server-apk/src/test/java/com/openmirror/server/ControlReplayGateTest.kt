package com.openmirror.server

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * F4① (cross-epoch control replay) + F4④ (window keyed to the handshake
 * keypair) — behavioral tests for SocketServer's control replay window.
 *
 * The window's decision logic is pure ([isControlReplay]); `decryptGated` is
 * private production surface driven through reflection with frames sealed by
 * the real ChaCha20-Poly1305 wire nonce, so the AEAD path is exercised
 * end-to-end. No test path reaches an android.util.Log call (plain-JVM
 * constraint, same precedent as DesktopTrustTest) — that is why the forged
 * fixture fails AEAD on the session-key path (no sessionKey installed) rather
 * than the control path, which logs on failure.
 */
class ControlReplayGateTest {

    // --- F4①: the pure gate ----------------------------------------------

    /**
     * A captured old-epoch frame stays decryptable under prevControlKey, but
     * on a single ordered stream it can never legitimately arrive after the
     * window has moved past its epoch — without this check it replayed
     * control events (worst case: a replayed Rekey regressing the keyset).
     */
    @Test
    fun staleEpochFrameIsRejectedByGate() {
        assertTrue(isControlReplay(epoch = 0, seq = 999, windowEpoch = 1, windowSeq = 3))
        assertTrue(isControlReplay(epoch = 0, seq = 1, windowEpoch = 1, windowSeq = 3))
        // The cross-session brick scenario (stale watermark vs a fresh epoch 0).
        assertTrue(isControlReplay(epoch = 0, seq = 1, windowEpoch = 3, windowSeq = 77))
    }

    @Test
    fun sameEpochSeqMustStrictlyIncrease() {
        assertTrue("lower seq", isControlReplay(epoch = 1, seq = 2, windowEpoch = 1, windowSeq = 5))
        assertTrue("equal seq", isControlReplay(epoch = 1, seq = 5, windowEpoch = 1, windowSeq = 5))
        assertTrue("higher seq passes", !isControlReplay(epoch = 1, seq = 6, windowEpoch = 1, windowSeq = 5))
    }

    @Test
    fun higherEpochPassesWindow() {
        // A rekey (Rust prepare_rekey: new_epoch = epoch + 1) legitimately
        // jumps the watermark forward — seq is not compared across epochs.
        assertTrue(!isControlReplay(epoch = 2, seq = 0, windowEpoch = 1, windowSeq = 40))
    }

    @Test
    fun freshWindowNeverBricksEpochZero() {
        // F4④: the reset watermark (-1, -1) must accept every epoch-0 frame
        // of a brand-new handshake, whatever the seq.
        assertTrue(!isControlReplay(epoch = 0, seq = 0, windowEpoch = -1, windowSeq = -1))
        assertTrue(!isControlReplay(epoch = 0, seq = Long.MAX_VALUE, windowEpoch = -1, windowSeq = -1))
    }

    // --- F4①/G0: window movement through the AEAD path --------------------

    /**
     * G0 (load-bearing): only an authenticated frame may move the watermark —
     * a forged frame with a huge seq must neither be counted nor freeze
     * control for the real desktop.
     */
    @Test
    fun forgedFrameCannotAdvanceOrFreezeTheWindow() {
        val s = newServer()
        val key = ByteArray(32) { 7 }
        set(s, "epoch", 0)
        set(s, "controlKey", key)
        // sessionKey stays null → AEAD path fails before any android.util.Log
        // call, keeping this a plain-JVM test.
        val forged = ControlWire(epoch = 0, seq = 999_999L, streamId = 1, ciphertext = ByteArray(8), tag = ByteArray(16))
        assertNull(decryptGated(s, forged))
        assertEquals(-1, get(s, "lastControlEpoch"))
        assertEquals(-1L, get(s, "lastControlSeq"))

        // Control is not frozen: the desktop's next real frame still opens.
        val plaintext = ByteArray(8) { 1 }
        assertNotNull(decryptGated(s, seal(key, 0, 1, 2, plaintext)))
        assertEquals(0, get(s, "lastControlEpoch"))
        assertEquals(1L, get(s, "lastControlSeq"))
    }

    @Test
    fun authenticatedCurrentEpochFrameAdvancesWindowAndExpiresPrevKeys() {
        val s = newServer()
        val k0 = ByteArray(32) { 10 }
        val k1 = ByteArray(32) { 11 }
        set(s, "epoch", 1)
        set(s, "controlKey", k1)
        set(s, "prevControlKey", k0)
        set(s, "prevSessionKey", ByteArray(32) { 12 })
        set(s, "lastControlEpoch", 0)
        set(s, "lastControlSeq", 4L)

        val plaintext = ByteArray(8) { 3 }
        assertArrayEquals(plaintext, decryptGated(s, seal(k1, 1, 5, 2, plaintext)))
        assertEquals(1, get(s, "lastControlEpoch"))
        assertEquals(5L, get(s, "lastControlSeq"))
        // F4①: first authenticated CURRENT-epoch frame expires the prev keys —
        // the epoch gate now rejects every lower-epoch frame before AEAD.
        assertNull(get(s, "prevControlKey"))
        assertNull(get(s, "prevSessionKey"))
    }

    @Test
    fun prevEpochFrameOpensWithPrevKeyUntilCurrentEpochAccepted() {
        val s = newServer()
        val k0 = ByteArray(32) { 20 }
        val k1 = ByteArray(32) { 21 }
        set(s, "epoch", 1)
        set(s, "controlKey", k1)
        set(s, "prevControlKey", k0)
        set(s, "prevSessionKey", ByteArray(32) { 22 })
        set(s, "lastControlEpoch", 0)
        set(s, "lastControlSeq", 4L)

        // In-flight old-epoch frame still opens under prevControlKey…
        val p0 = ByteArray(8) { 1 }
        assertArrayEquals(p0, decryptGated(s, seal(k0, 0, 5, 2, p0)))
        assertEquals(0, get(s, "lastControlEpoch"))
        assertEquals(5L, get(s, "lastControlSeq"))
        assertNotNull("prev key must survive its own epoch's frames", get(s, "prevControlKey"))

        // …until the first authenticated current-epoch frame expires it…
        val p1 = ByteArray(8) { 2 }
        assertArrayEquals(p1, decryptGated(s, seal(k1, 1, 6, 2, p1)))
        assertEquals(1, get(s, "lastControlEpoch"))
        assertNull(get(s, "prevControlKey"))
        assertNull(get(s, "prevSessionKey"))

        // …after which the GATE (not the key) refuses any epoch-0 replay.
        assertTrue(isControlReplay(epoch = 0, seq = 6, windowEpoch = 1, windowSeq = 6))
    }

    // --- F4④: watermark keyed to the handshake keypair ---------------------

    @Test
    fun resetReplayWindowClearsStaleSessionState() {
        val s = newServer()
        // Stale watermark left by session A (epoch 3, seq 77) + live prev keys.
        set(s, "prevSessionKey", ByteArray(32) { 1 })
        set(s, "prevControlKey", ByteArray(32) { 2 })
        set(s, "lastControlSeq", 77L)
        set(s, "lastControlEpoch", 3)

        resetWindow(s)
        assertNull(get(s, "prevSessionKey"))
        assertNull(get(s, "prevControlKey"))
        assertEquals(-1L, get(s, "lastControlSeq"))
        assertEquals(-1, get(s, "lastControlEpoch"))

        // Fresh handshake installs keys at epoch 0 — its first frame must NOT
        // be rejected by the old watermark (F4①'s epoch gate would say 0 < 3).
        val key = ByteArray(32) { 9 }
        set(s, "epoch", 0)
        set(s, "controlKey", key)
        val plaintext = ByteArray(8) { 4 }
        assertNotNull(
            "fresh session's epoch-0 frame must open",
            decryptGated(s, seal(key, 0, 1, 2, plaintext)),
        )
        assertEquals(0, get(s, "lastControlEpoch"))
        assertEquals(1L, get(s, "lastControlSeq"))
    }

    // --- wiring: reset call sites + gate-before-AEAD ordering --------------

    @Test
    fun windowResetsAtEveryNewHandshakeAndGateRunsBeforeAead() {
        val src = serverApkSource("src/main/java/com/openmirror/server/SocketServer.kt")

        // F4④: reset on BOTH paths that install a fresh keypair — the
        // new-connection accept AND the handshake itself.
        val accept = src.substring(
            src.indexOf("Waiting for accept"),
            src.indexOf("val sas = performHandshake"),
        )
        assertTrue("accept path must reset the replay window", accept.contains("resetReplayWindow()"))

        val handshake = src.substring(
            src.indexOf("private fun performHandshake"),
            src.indexOf("private fun readExact("),
        )
        assertTrue("handshake key install must reset the replay window", handshake.contains("resetReplayWindow()"))

        // F4① wiring: gate → AEAD → advance (strictly after decryption).
        val gated = src.substring(
            src.indexOf("private fun decryptGated"),
            src.indexOf("private fun handleControlFrame"),
        )
        val gate = gated.indexOf("isControlReplay(")
        val aead = gated.indexOf("decryptWithEpoch(")
        val advance = gated.indexOf("lastControlEpoch = wire.epoch")
        assertTrue("replay gate must run before AEAD", gate in 0 until aead)
        assertTrue("window must advance only after AEAD success", aead < advance)
    }

    // --- fixtures ----------------------------------------------------------

    private fun newServer(): SocketServer = SocketServer(port = 0)

    private fun set(server: SocketServer, field: String, value: Any) {
        SocketServer::class.java.getDeclaredField(field).apply {
            isAccessible = true
            set(server, value)
        }
    }

    private fun get(server: SocketServer, field: String): Any? =
        SocketServer::class.java.getDeclaredField(field).apply { isAccessible = true }.get(server)

    private fun decryptGated(server: SocketServer, wire: ControlWire): ByteArray? =
        SocketServer::class.java
            .getDeclaredMethod("decryptGated", ControlWire::class.java, String::class.java)
            .apply { isAccessible = true }
            .invoke(server, wire, "test") as ByteArray?

    private fun resetWindow(server: SocketServer) {
        SocketServer::class.java.getDeclaredMethod("resetReplayWindow")
            .apply { isAccessible = true }
            .invoke(server)
    }

    /** Seal a control envelope exactly as the desktop does (wire nonce + CONTROL_AAD). */
    private fun seal(key: ByteArray, epoch: Int, seq: Long, streamId: Int, plaintext: ByteArray): ControlWire {
        val cipher = Cipher.getInstance("ChaCha20-Poly1305")
        cipher.init(
            Cipher.ENCRYPT_MODE,
            SecretKeySpec(key, "ChaCha20-Poly1305"),
            IvParameterSpec(buildWireNonce(epoch, seq, streamId)),
        )
        cipher.updateAAD("openmirror-control".toByteArray())
        val out = cipher.doFinal(plaintext)
        return ControlWire(
            epoch = epoch,
            seq = seq,
            streamId = streamId,
            ciphertext = out.copyOfRange(0, out.size - 16),
            tag = out.copyOfRange(out.size - 16, out.size),
        )
    }
}
