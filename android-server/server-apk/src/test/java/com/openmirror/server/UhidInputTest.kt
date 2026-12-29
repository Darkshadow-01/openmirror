package com.openmirror.server

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * UHID helper contract: no device opens before the authorized session enables
 * the mode, reports are bounded/encoded, every mapped desktop keycode has a
 * HID usage, unsupported /dev/uhid rolls back cleanly, and disconnect destroys
 * the devices.
 */
class UhidInputTest {

    private class FakeHandle : UhidHandle {
        val reports = mutableListOf<ByteArray>()
        var closed = false
        var sendOk = true
        override fun send(report: ByteArray): Boolean {
            if (closed) return false
            if (!sendOk) return false
            reports += report.copyOf()
            return true
        }
        override fun close() {
            closed = true
        }
    }

    private class FakeBackend(
        var keyboard: FakeHandle? = FakeHandle(),
        var mouse: FakeHandle? = FakeHandle(),
    ) : UhidBackend {
        var keyboardOpens = 0
        var mouseOpens = 0
        val opened = mutableListOf<UhidHandle>()
        override fun openKeyboard(): UhidHandle? {
            keyboardOpens++
            return keyboard?.also { opened += it }
        }
        override fun openMouse(): UhidHandle? {
            mouseOpens++
            return mouse?.also { opened += it }
        }
    }

    @Test
    fun noDeviceExistsBeforeAuthorizedEnableAndDisableDestroysBoth() {
        val backend = FakeBackend()
        val controller = UhidController(backend)
        assertFalse(controller.isEnabled)
        assertEquals(0, backend.keyboardOpens)
        assertEquals(0, backend.mouseOpens)
        assertFalse("keys must fall back before enable", controller.key(29, 0))
        assertFalse("mouse must be unavailable before enable", controller.mouse(1, 2, 1))
        assertEquals(0, backend.keyboardOpens)

        assertTrue(controller.enable())
        assertTrue(controller.isEnabled)
        assertEquals(1, backend.keyboardOpens)
        assertEquals(1, backend.mouseOpens)
        assertTrue(controller.key(29, 0))
        assertTrue(controller.mouse(5, -7, 1))

        assertTrue("enable is idempotent", controller.enable())
        assertEquals(1, backend.keyboardOpens)

        controller.disable()
        assertFalse(controller.isEnabled)
        assertTrue(backend.opened.all { (it as FakeHandle).closed })
        assertFalse(controller.key(29, 0))
        assertFalse(controller.mouse(0, 0, 0))
    }

    @Test
    fun unavailableUhidFailsHonestlyAndRollsBack() {
        val keyboardOnly = FakeBackend(mouse = null)
        val controller = UhidController(keyboardOnly)
        assertFalse(controller.enable())
        assertFalse(controller.isEnabled)
        assertTrue("half-created keyboard device must be closed", keyboardOnly.keyboard!!.closed)

        val noKernel = FakeBackend(keyboard = null, mouse = FakeHandle())
        val noDevice = UhidController(noKernel)
        assertFalse(noDevice.enable())
        assertEquals(0, noKernel.mouseOpens)
        assertFalse(noDevice.key(29, 0))
    }

    @Test
    fun sendFailureDisablesAndFallsBack() {
        val backend = FakeBackend()
        val controller = UhidController(backend)
        assertTrue(controller.enable())
        backend.keyboard!!.sendOk = false
        assertFalse(controller.key(29, 0))
        assertFalse(controller.isEnabled)
        assertTrue(backend.opened.all { (it as FakeHandle).closed })
    }

    @Test
    fun keyboardReportTracksModifiersKeysAndRepeat() {
        val backend = FakeBackend()
        val controller = UhidController(backend)
        assertTrue(controller.enable())
        val keyboard = backend.keyboard!!

        assertTrue(controller.key(29, 0)) // A down -> HID usage 0x04
        assertArrayEquals(byteArrayOf(0, 0, 0x04, 0, 0, 0, 0, 0), keyboard.reports.last())
        assertTrue(controller.key(29, 0)) // repeat sends the same held report
        assertArrayEquals(byteArrayOf(0, 0, 0x04, 0, 0, 0, 0, 0), keyboard.reports.last())
        assertTrue(controller.key(59, 0)) // Left Shift -> modifier bit 0x02
        assertArrayEquals(byteArrayOf(0x02, 0, 0x04, 0, 0, 0, 0, 0), keyboard.reports.last())
        assertTrue(controller.key(29, 1))
        assertArrayEquals(byteArrayOf(0x02, 0, 0, 0, 0, 0, 0, 0), keyboard.reports.last())
        assertTrue(controller.key(59, 1))
        assertArrayEquals(byteArrayOf(0, 0, 0, 0, 0, 0, 0, 0), keyboard.reports.last())

        // Nav raw keycodes have no HID usage: helper falls back to injection.
        assertFalse(controller.key(3, 0)) // HOME
        assertFalse(controller.key(4, 0)) // BACK
        assertFalse(controller.key(187, 0)) // APP_SWITCH
        assertFalse(controller.key(9999, 0))
    }

    @Test
    fun keyboardOverflowRolloverClearsWhenReleased() {
        val backend = FakeBackend()
        val controller = UhidController(backend)
        assertTrue(controller.enable())
        val keyboard = backend.keyboard!!
        for (keycode in 29..34) assertTrue(controller.key(keycode, 0))
        // 7th simultaneous key reports HID ErrorRollOver (all usages 0x01).
        assertTrue(controller.key(35, 0))
        assertArrayEquals(ByteArray(8).also { it[2] = 1; it[3] = 1; it[4] = 1; it[5] = 1; it[6] = 1; it[7] = 1 }, keyboard.reports.last())
        // Releasing the overflowed key clears the rollover and restores held keys.
        assertTrue(controller.key(35, 1))
        assertArrayEquals(byteArrayOf(0, 0, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09), keyboard.reports.last())
    }

    @Test
    fun hidMappingCoversEveryKeycodeInDesktopSharedMap() {
        // Exact Android keycode set produced by crates/desktop/src/controls/input.rs map_keycode.
        val mapped = buildList {
            addAll(29..54) // KeyA..KeyZ
            addAll(7..16) // Digit0..Digit9
            addAll(131..142) // F1..F12
            addAll(listOf(
                66, 160, 67, 61, 62, 111, 112, 124,
                59, 60, 113, 114, 57, 58, 117, 118,
                115, 143, 116, 120, 121, 82,
                21, 22, 19, 20, 122, 123, 92, 93,
                55, 56, 69, 70, 76, 74, 75, 71, 72, 73, 217, 216, 68,
            ))
            addAll(144..161) // Numpad0..9, /, *, -, +, ., ,, Enter, =
            addAll(listOf(85, 86, 87, 88, 89, 90, 164, 25, 24))
        }
        for (keycode in mapped) {
            assertTrue(
                "Android keycode $keycode needs a HID usage or modifier bit",
                hidKeyUsage(keycode) != null || hidModifierBit(keycode) != 0,
            )
        }
    }

    @Test
    fun relativeMouseReportCarriesButtonBitmapAndSignedDeltas() {
        val backend = FakeBackend()
        val controller = UhidController(backend)
        assertTrue(controller.enable())
        assertTrue(controller.mouse(-32768, 32767, 0b0001_0101))
        val report = backend.mouse!!.reports.last()
        assertEquals(5, report.size)
        assertEquals(0b0001_0101.toByte(), report[0])
        assertEquals(-32768, ByteBuffer.wrap(report, 1, 2).order(ByteOrder.LITTLE_ENDIAN).short.toInt())
        assertEquals(32767, ByteBuffer.wrap(report, 3, 2).order(ByteOrder.LITTLE_ENDIAN).short.toInt())
    }

    @Test
    fun uhidEventEncodingMatchesKernelPackedStructOffsets() {
        val descriptor = byteArrayOf(0x05, 0x01, 0x09, 0x02)
        val create = encodeUhidCreate2("OpenMirror Test", descriptor)
        assertEquals(UHID_CREATE2, ByteBuffer.wrap(create, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int)
        assertEquals(280 + descriptor.size, create.size)
        assertEquals(descriptor.size, ByteBuffer.wrap(create, 260, 2).order(ByteOrder.LITTLE_ENDIAN).short.toInt())
        assertEquals(0x03, ByteBuffer.wrap(create, 262, 2).order(ByteOrder.LITTLE_ENDIAN).short.toInt())
        assertArrayEquals(descriptor, create.copyOfRange(280, create.size))
        assertTrue(String(create, 4, 128, Charsets.US_ASCII).startsWith("OpenMirror Test"))

        val input = encodeUhidInput2(byteArrayOf(1, 2, 3))
        assertEquals(UHID_INPUT2, ByteBuffer.wrap(input, 0, 4).order(ByteOrder.LITTLE_ENDIAN).int)
        assertEquals(3, ByteBuffer.wrap(input, 4, 2).order(ByteOrder.LITTLE_ENDIAN).short.toInt())
        assertArrayEquals(byteArrayOf(1, 2, 3), input.copyOfRange(6, input.size))

        val destroy = encodeUhidDestroy()
        assertEquals(4, destroy.size)
        assertEquals(UHID_DESTROY, ByteBuffer.wrap(destroy).order(ByteOrder.LITTLE_ENDIAN).int)

        assertTrue(HID_KEYBOARD_DESCRIPTOR.size > 8)
        assertTrue(HID_MOUSE_DESCRIPTOR.size > 8)
        assertEquals(0xC0.toByte(), HID_KEYBOARD_DESCRIPTOR.last())
        assertEquals(0xC0.toByte(), HID_MOUSE_DESCRIPTOR.last())
    }
}
