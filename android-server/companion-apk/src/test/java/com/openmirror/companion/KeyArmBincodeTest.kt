package com.openmirror.companion

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.fail
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Finding 3 (G0 "4th wire drift") — byte-level regression for the WiFi key
 * arm. Hand-built plaintext per the Rust wire specification
 * crates/core/src/protocol/control.rs (bincode 1.x default config:
 * little-endian, fixed-width integers, enum variant tag = u32):
 *
 *   enum ControlEvent { Touch, Key, … } → 4B LE u32 variant tag (Key = 1)
 *   struct KeyEvent {
 *     keycode: u32           → 4B LE
 *     action: KeyAction      → 4B LE u32 variant tag (Down=0, Up=1)
 *     character: Option<char> → 1B tag (0=None / 1=Some) + char as 4B LE u32
 *     modifiers: u32         → 4B LE
 *     timestamp_us: u64      → 8B LE
 *   }
 *
 * The old parse read the Option tag as a 4B int → 3-byte offset drift: the
 * None-case underflowed the buffer (injectKey never ran — key input dead),
 * the Some-case read garbage modifiers/timestamp.
 */
class KeyArmBincodeTest {

    private fun buf(capacity: Int): ByteBuffer =
        ByteBuffer.allocate(capacity).order(ByteOrder.LITTLE_ENDIAN)

    /** ControlEvent::Key with Option<char> = None: 4+4+4+1+4+8 = 25 bytes. */
    private fun noneCharKeyPlaintext(
        keycode: Int,
        action: Int,
        modifiers: Int,
        timestampUs: Long
    ): ByteArray {
        val b = buf(4 + 4 + 4 + 1 + 4 + 8)
        b.putInt(1)            // ControlEvent::Key variant tag (u32 LE)
        b.putInt(keycode)      // KeyEvent.keycode: u32
        b.putInt(action)       // KeyEvent.action: KeyAction enum → u32 tag
        b.put(0)               // Option<char>::None — 1 byte
        b.putInt(modifiers)    // KeyEvent.modifiers: u32
        b.putLong(timestampUs) // KeyEvent.timestamp_us: u64
        return b.array()
    }

    /** ControlEvent::Key with Option<char> = Some: 4+4+4+1+4+4+8 = 29 bytes. */
    private fun someCharKeyPlaintext(
        keycode: Int,
        action: Int,
        character: Int,
        modifiers: Int,
        timestampUs: Long
    ): ByteArray {
        val b = buf(4 + 4 + 4 + 1 + 4 + 4 + 8)
        b.putInt(1)            // ControlEvent::Key variant tag (u32 LE)
        b.putInt(keycode)      // KeyEvent.keycode: u32
        b.putInt(action)       // KeyEvent.action: KeyAction enum → u32 tag
        b.put(1)               // Option<char>::Some — 1 byte
        b.putInt(character)    // char as u32 (4B LE)
        b.putInt(modifiers)    // KeyEvent.modifiers: u32
        b.putLong(timestampUs) // KeyEvent.timestamp_us: u64
        return b.array()
    }

    @Test
    fun noneCharacterArmParsesWithExactFieldWidths() {
        val bytes = noneCharKeyPlaintext(
            keycode = 30, action = 0, modifiers = 0, timestampUs = 123_456_789L
        )
        assertEquals("None-case layout must be 25 bytes", 25, bytes.size)

        val b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals("ControlEvent::Key variant tag", 1, b.int)
        val key = parseKeyControlEvent(b)
        assertEquals(30, key.keycode)
        assertEquals(0, key.action)
        assertNull("Option<char> = None", key.character)
        assertEquals(0, key.modifiers)
        assertEquals(123_456_789L, key.timestampUs)
        assertEquals("bincode layout must be fully consumed — offset drift", 0, b.remaining())
    }

    @Test
    fun someCharacterArmParsesAtBincodeWidthWithoutDrift() {
        // modifiers=1 is the discriminator: the old 4B-tag read swallowed the
        // 1B Option tag + 3 char bytes, leaving modifiers/timestamp garbage.
        val bytes = someCharKeyPlaintext(
            keycode = 65, action = 1, character = 0x41, modifiers = 1, timestampUs = 987_654_321L
        )
        assertEquals("Some-case layout must be 29 bytes", 29, bytes.size)

        val b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(1, b.int)
        val key = parseKeyControlEvent(b)
        assertEquals(65, key.keycode)
        assertEquals(1, key.action) // KeyAction::Up = variant tag 1
        assertEquals(0x41, key.character) // 'A'
        assertEquals(1, key.modifiers)
        assertEquals(987_654_321L, key.timestampUs)
        assertEquals("bincode layout must be fully consumed — offset drift", 0, b.remaining())
    }

    @Test
    fun characterUsesFullU32Width() {
        // bincode serializes char as u32 — code points above the BMP must
        // survive the parse (an Int/byte-width shortcut would corrupt them).
        val bytes = someCharKeyPlaintext(
            keycode = 42, action = 0, character = 0x1F600, modifiers = 0, timestampUs = 1L
        )
        val b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(1, b.int)
        val key = parseKeyControlEvent(b)
        assertEquals(0x1F600, key.character)
        assertEquals(0, b.remaining())
    }

    @Test
    fun malformedOptionTagIsRejected() {
        val b = buf(4 + 4 + 4 + 1 + 4 + 8)
        b.putInt(1)            // ControlEvent::Key variant tag (u32 LE)
        b.putInt(1)            // keycode
        b.putInt(0)            // action
        b.put(2)               // not a bincode Option tag (0/1 only)
        b.flip()
        assertEquals(1, b.int) // consume variant, as the live dispatch does
        try {
            parseKeyControlEvent(b)
            fail("invalid Option<char> tag must be rejected")
        } catch (expected: IllegalArgumentException) {
            // fail closed instead of silently desyncing the arm
        }
    }
}
