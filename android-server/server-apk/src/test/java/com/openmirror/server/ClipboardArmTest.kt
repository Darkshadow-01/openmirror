package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * C3 (Direction B) — the Clipboard arm (`ControlEvent` variant 5):
 *
 *  1. fail-closed payload validation (variant, byte cap, bounds, strict UTF-8)
 *     runs BEFORE `setPrimaryClip` — malformed input must never reach the
 *     binder, and a forged bincode length must never reach an allocation;
 *  2. the arm lives INSIDE the P1 trust gate (pre-TOFU peer → no clipboard
 *     write at all) and is only called from there;
 *  3. the clipboard text is never logged (AGENTS.md hard rule: clipboard is
 *     password/2FA-class data).
 *
 * Pure-JVM parse tests + source contract, the same styles as
 * ControlReplayGateTest / TrustReceiverContractTest — no android.* call is
 * executed on the unit-test path.
 */
class ClipboardArmTest {

    private val src: String by lazy {
        serverApkSource("src/main/java/com/openmirror/server/SocketServer.kt")
    }

    /** Bincode 1.x layout: [4B LE variant][8B LE byte length][bytes]. */
    private fun payload(variant: Int, declaredLen: Long, text: ByteArray): ByteArray {
        val b = ByteBuffer.allocate(12 + text.size).order(ByteOrder.LITTLE_ENDIAN)
        b.putInt(variant)
        b.putLong(declaredLen)
        b.put(text)
        return b.array()
    }

    private fun valid(text: String): ByteArray {
        val bytes = text.toByteArray(Charsets.UTF_8)
        return payload(5, bytes.size.toLong(), bytes)
    }

    // --- 1. fail-closed validation ---------------------------------------

    @Test
    fun validPayloadParsesVerbatim() {
        // Clipboard content is verbatim — newlines/tabs must survive intact.
        val text = "line1\nline2\ttab ✓"
        assertEquals(text, parseClipboardText(valid(text)))
    }

    @Test
    fun lengthFieldCountsBytesNotChars() {
        val text = "🚀🚀🚀" // 3 code points, 12 UTF-8 bytes
        val p = valid(text)
        assertEquals(12L, ByteBuffer.wrap(p, 4, 8).order(ByteOrder.LITTLE_ENDIAN).long)
        assertEquals(text, parseClipboardText(p))
    }

    @Test
    fun variantTagMustBeFive() {
        for (variant in intArrayOf(0, 1, 2, 3, 4, 6, -1)) {
            assertNull("variant $variant must not parse as Clipboard", parseClipboardText(payload(variant, 3, byteArrayOf(0x61, 0x62, 0x63))))
        }
    }

    @Test
    fun emptyAndTruncatedPayloadsAreRejected() {
        assertNull("empty text", parseClipboardText(payload(5, 0, ByteArray(0))))
        assertNull("truncated header", parseClipboardText(ByteArray(11)))
    }

    @Test
    fun declaredLengthBeyondArrivedBytesIsRejected() {
        // Claims 4 bytes, carries 1 — must fail closed before any allocation.
        assertNull(parseClipboardText(payload(5, 4, byteArrayOf(0x61))))
    }

    @Test
    fun forgedU64LengthIsRejectedWithoutAllocating() {
        assertNull("all-ones u64", parseClipboardText(payload(5, -1L, "x".toByteArray())))
        assertNull("Long.MAX_VALUE", parseClipboardText(payload(5, Long.MAX_VALUE, "x".toByteArray())))
        assertNull("Int.MAX_VALUE-ish", parseClipboardText(payload(5, 0x7FFF_FFFFL, "x".toByteArray())))
    }

    @Test
    fun malformedUtf8IsRejected() {
        assertNull(parseClipboardText(payload(5, 2, byteArrayOf(0xC3.toByte(), 0x28))))
    }

    @Test
    fun lengthCapIsInclusiveAndMatchesRust() {
        // Pinned to Rust protocol::control::CLIPBOARD_TEXT_MAX_BYTES (also
        // asserted from android_wire_contract.rs so the sides can't drift).
        assertEquals(262144, CLIPBOARD_TEXT_MAX_BYTES)

        val atCap = ByteArray(CLIPBOARD_TEXT_MAX_BYTES) { 0x61 }
        assertEquals(
            "cap is inclusive",
            CLIPBOARD_TEXT_MAX_BYTES,
            parseClipboardText(payload(5, atCap.size.toLong(), atCap))!!.length,
        )
        val overCap = ByteArray(CLIPBOARD_TEXT_MAX_BYTES + 1) { 0x61 }
        assertNull(
            "cap+1 must be rejected",
            parseClipboardText(payload(5, overCap.size.toLong(), overCap)),
        )
    }

    // --- 2. gate: the arm can only run post-trust ------------------------

    @Test
    fun clipboardArmLandsInsideTheTrustGate() {
        val dispatch = src.substringAfter("private fun dispatchControlEvent")
            .substringBefore("\n    private fun")

        val gateAt = dispatch.indexOf("if (!controlAuthorized)")
        val armAt = dispatch.indexOf("5 -> { // Clipboard")
        assertTrue("dispatch must open with the trust gate", gateAt >= 0)
        assertTrue("Clipboard arm missing from gated dispatch", armAt >= 0)
        assertTrue("pre-TOFU peers must not reach the clipboard arm", gateAt < armAt)
        // F1: position alone stays green if the gate's `return` is deleted
        // (arms would then run pre-TOFU) — pin that the gate BLOCK itself
        // early-exits. `[^}]*` (not `[\s\S]{0,400}`) so a later `return`
        // outside the block (e.g. `if (data.size < 4) return`) can't
        // satisfy the match after the gate's return is removed.
        assertTrue(
            "controlAuthorized gate must early-exit inside its own block",
            Regex("""if \(!controlAuthorized\) \{[^}]*\breturn\b""")
                .containsMatchIn(dispatch),
        )

        val arm = dispatch.substringAfter("5 -> { // Clipboard").substringBefore("else ->")
        val parseAt = arm.indexOf("parseClipboardText(")
        val writeAt = arm.indexOf("setClipboardText(")
        assertTrue("arm must validate the payload", parseAt >= 0)
        assertTrue("arm must write the clipboard", writeAt >= 0)
        assertTrue("validation must precede the binder call", parseAt < writeAt)
    }

    @Test
    fun clipboardDecodeIsOnlyCalledFromTheGatedDispatch() {
        // One definition (`fun parseClipboardText`) and one call total — the
        // arm inside the gated dispatch (position asserted above).
        val definitions = Regex("""fun parseClipboardText""").findAll(src).count()
        val total = Regex("""parseClipboardText\(""").findAll(src).count()
        assertEquals("one parse helper", 1, definitions)
        assertEquals("helper definition + exactly one call site", 2, total)
    }

    @Test
    fun clipboardWriterIsOnlyCalledFromTheGatedDispatch() {
        // F2: same contract as the decoder — one definition (`fun
        // setClipboardText`) plus exactly one call site (the gated arm). An
        // extra writer outside the trust gate must fail this test.
        val definitions = Regex("""fun setClipboardText""").findAll(src).count()
        val total = Regex("""setClipboardText\(""").findAll(src).count()
        assertEquals("one writer helper", 1, definitions)
        assertEquals("helper definition + exactly one call site", 2, total)
    }

    // --- 3. the text never reaches a log ---------------------------------

    @Test
    fun clipboardTextIsNeverLogged() {
        // Hard rule from AGENTS.md: clipboard payloads are password/2FA-class.
        // No Log.* call anywhere in this file may carry the payload — fixed
        // messages and byte lengths only.
        val offenders = Regex("""Log\.[a-z]+\([^\n]*\btext\b""")
            .findAll(src)
            .map { it.value }
            .toList()
        assertTrue("clipboard text must never be logged: $offenders", offenders.isEmpty())
    }
}
