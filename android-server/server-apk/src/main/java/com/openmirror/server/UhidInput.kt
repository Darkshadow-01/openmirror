package com.openmirror.server

import java.io.IOException
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder

// Linux uhid.h ABI (packed structs; short writes are zero-extended by the kernel).
internal const val UHID_DESTROY = 1
internal const val UHID_CREATE2 = 11
internal const val UHID_INPUT2 = 12
internal const val HID_BUS_USB = 0x03
internal const val HID_REPORT_LEN = 8
internal const val MOUSE_REPORT_LEN = 5

/** Boot keyboard with full key-usage range (media keys included). */
internal val HID_KEYBOARD_DESCRIPTOR = intArrayOf(
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01,
    0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01,
    0x75, 0x01, 0x95, 0x08, 0x81, 0x02,
    0x95, 0x01, 0x75, 0x08, 0x81, 0x01,
    0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02,
    0x95, 0x01, 0x75, 0x03, 0x91, 0x01,
    0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x26, 0xFF, 0x00,
    0x05, 0x07, 0x19, 0x00, 0x29, 0xFF, 0x81, 0x00,
    0xC0,
).map { it.toByte() }.toByteArray()

/** 8-button relative mouse: [buttons u8][dx i16 LE][dy i16 LE]. */
internal val HID_MOUSE_DESCRIPTOR = intArrayOf(
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01,
    0x09, 0x01, 0xA1, 0x00,
    0x05, 0x09, 0x19, 0x01, 0x29, 0x08, 0x15, 0x00, 0x25, 0x01,
    0x95, 0x08, 0x75, 0x01, 0x81, 0x02,
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31,
    0x16, 0x00, 0x80, 0x26, 0xFF, 0x7F,
    0x75, 0x10, 0x95, 0x02, 0x81, 0x06,
    0xC0, 0xC0,
).map { it.toByte() }.toByteArray()

internal fun encodeUhidDestroy(): ByteArray =
    ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(UHID_DESTROY).array()

internal fun encodeUhidCreate2(
    name: String,
    descriptor: ByteArray,
    bus: Int = HID_BUS_USB,
    vendor: Int = 0x4F4D,
    product: Int = 0x4849,
    version: Int = 1,
): ByteArray {
    val buf = ByteBuffer.allocate(280 + descriptor.size).order(ByteOrder.LITTLE_ENDIAN)
    buf.putInt(UHID_CREATE2)
    val nameBytes = name.toByteArray(Charsets.UTF_8)
    buf.put(nameBytes, 0, minOf(nameBytes.size, 127)) // zero-padded name[128]
    buf.position(260)
    buf.putShort(descriptor.size.toShort())
    buf.putShort(bus.toShort())
    buf.putInt(vendor)
    buf.putInt(product)
    buf.putInt(version)
    buf.putInt(0) // country
    buf.put(descriptor)
    return buf.array()
}

internal fun encodeUhidInput2(report: ByteArray): ByteArray =
    ByteBuffer.allocate(6 + report.size).order(ByteOrder.LITTLE_ENDIAN)
        .putInt(UHID_INPUT2)
        .putShort(report.size.toShort())
        .put(report)
        .array()

/** Android KeyEvent keycode -> HID keyboard usage (page 0x07); null = unmapped. */
internal fun hidKeyUsage(keycode: Int): Int? = when (keycode) {
    in 29..54 -> 0x04 + (keycode - 29) // A..Z
    7 -> 0x27 // 0
    in 8..16 -> 0x1E + (keycode - 8) // 1..9
    in 131..142 -> 0x3A + (keycode - 131) // F1..F12
    66 -> 0x28 // Enter
    67 -> 0x2A // Backspace
    61 -> 0x2B // Tab
    62 -> 0x2C // Space
    111 -> 0x29 // Escape
    112 -> 0x4C // Delete
    124 -> 0x49 // Insert
    115 -> 0x39 // CapsLock
    143 -> 0x53 // NumLock
    116 -> 0x47 // ScrollLock
    120 -> 0x46 // PrintScreen
    121 -> 0x48 // Pause
    82 -> 0x65 // ContextMenu
    21 -> 0x50 // ArrowLeft
    22 -> 0x4F // ArrowRight
    19 -> 0x52 // ArrowUp
    20 -> 0x51 // ArrowDown
    122 -> 0x4A // Home (Move Home)
    123 -> 0x4D // End (Move End)
    92 -> 0x4B // PageUp
    93 -> 0x4E // PageDown
    55 -> 0x36 // Comma
    56 -> 0x37 // Period
    69 -> 0x2D // Minus
    70 -> 0x2E // Equal
    76 -> 0x38 // Slash
    74 -> 0x33 // Semicolon
    75 -> 0x34 // Quote
    71 -> 0x2F // BracketLeft
    72 -> 0x30 // BracketRight
    73 -> 0x31 // Backslash
    68 -> 0x35 // Backquote
    217 -> 0x87 // IntlRo
    216 -> 0x89 // IntlYen
    144 -> 0x62 // Numpad0
    in 145..153 -> 0x59 + (keycode - 145) // Numpad1..9
    154 -> 0x54 // NumpadDivide
    155 -> 0x55 // NumpadMultiply
    156 -> 0x56 // NumpadSubtract
    157 -> 0x57 // NumpadAdd
    158 -> 0x63 // NumpadDecimal
    159 -> 0x85 // NumpadComma
    160 -> 0x58 // NumpadEnter
    161 -> 0x67 // NumpadEqual
    85 -> 0xCD // MediaPlayPause
    86 -> 0xB7 // MediaStop
    87 -> 0xB5 // MediaTrackNext
    88 -> 0xB6 // MediaTrackPrevious
    89 -> 0xB4 // MediaRewind
    90 -> 0xB3 // MediaFastForward
    164 -> 0xE2 // AudioVolumeMute
    25 -> 0xEA // AudioVolumeDown
    24 -> 0xE9 // AudioVolumeUp
    else -> null
}

/** Android modifier keycode -> HID keyboard modifier byte bit; 0 = not a modifier. */
internal fun hidModifierBit(keycode: Int): Int = when (keycode) {
    113 -> 0x01 // ControlLeft
    59 -> 0x02 // ShiftLeft
    57 -> 0x04 // AltLeft
    117 -> 0x08 // MetaLeft
    114 -> 0x10 // ControlRight
    60 -> 0x20 // ShiftRight
    58 -> 0x40 // AltRight
    118 -> 0x80 // MetaRight
    else -> 0
}

internal interface UhidHandle {
    fun send(report: ByteArray): Boolean
    fun close()
}

internal interface UhidBackend {
    fun openKeyboard(): UhidHandle?
    fun openMouse(): UhidHandle?
}

/**
 * State machine for the optional physical HID mode. The controller never
 * opens a device until enable() is called from the token-authenticated helper
 * after an authorized trusted InputMode command, and destroy() closes both
 * fds on disable or helper session end.
 */
internal class UhidController(private val backend: UhidBackend) {
    @Volatile
    var isEnabled: Boolean = false
        private set

    private var keyboard: UhidHandle? = null
    private var mouse: UhidHandle? = null
    private var modifiers = 0
    private val keys = LinkedHashSet<Int>()

    @Synchronized
    fun enable(): Boolean {
        if (isEnabled) return true
        val kb = backend.openKeyboard() ?: return false
        val ms = backend.openMouse()
        if (ms == null) {
            closeQuietly(kb)
            return false
        }
        keyboard = kb
        mouse = ms
        modifiers = 0
        keys.clear()
        isEnabled = true
        return true
    }

    @Synchronized
    fun disable() {
        isEnabled = false
        keyboard?.let(::closeQuietly)
        mouse?.let(::closeQuietly)
        keyboard = null
        mouse = null
        modifiers = 0
        keys.clear()
    }

    @Synchronized
    fun key(keycode: Int, action: Int): Boolean {
        if (!isEnabled || action !in 0..1) return false
        val handle = keyboard ?: return false
        val modBit = hidModifierBit(keycode)
        if (modBit != 0) {
            modifiers = if (action == 0) modifiers or modBit else modifiers and modBit.inv()
            return sendKeyboard(handle)
        }
        val usage = hidKeyUsage(keycode) ?: return false
        if (action == 0) {
            if (usage !in keys) {
                if (keys.size >= 6) {
                    val rollover = ByteArray(HID_REPORT_LEN)
                    rollover[0] = modifiers.toByte()
                    for (slot in 2 until HID_REPORT_LEN) rollover[slot] = 0x01
                    return sendReport(handle, rollover)
                }
                keys += usage
            }
        } else {
            // Always send on release so an overflow rollover report clears even
            // when the released key was not stored in the six-key report.
            keys.remove(usage)
        }
        return sendKeyboard(handle)
    }

    @Synchronized
    fun mouse(dx: Int, dy: Int, buttons: Int): Boolean {
        if (!isEnabled) return false
        if (dx !in Short.MIN_VALUE..Short.MAX_VALUE ||
            dy !in Short.MIN_VALUE..Short.MAX_VALUE ||
            buttons !in 0..255
        ) return false
        val handle = mouse ?: return false
        val report = ByteBuffer.allocate(MOUSE_REPORT_LEN).order(ByteOrder.LITTLE_ENDIAN)
            .put(buttons.toByte())
            .putShort(dx.toShort())
            .putShort(dy.toShort())
            .array()
        return sendReport(handle, report)
    }

    private fun sendKeyboard(handle: UhidHandle): Boolean {
        val report = ByteArray(HID_REPORT_LEN)
        report[0] = modifiers.toByte()
        var slot = 2
        for (usage in keys) {
            if (slot >= HID_REPORT_LEN) break
            report[slot++] = usage.toByte()
        }
        return sendReport(handle, report)
    }

    private fun sendReport(handle: UhidHandle, report: ByteArray): Boolean {
        if (handle.send(report)) return true
        // Device write failed: drop the mode so keys fall back to injection.
        disable()
        return false
    }

    private fun closeQuietly(handle: UhidHandle) {
        try {
            handle.close()
        } catch (_: Exception) {
        }
    }
}

private class FileUhidHandle(
    private val out: RandomAccessFile,
) : UhidHandle {
    override fun send(report: ByteArray): Boolean = try {
        out.write(encodeUhidInput2(report))
        true
    } catch (_: IOException) {
        false
    }

    override fun close() {
        try {
            out.write(encodeUhidDestroy())
        } catch (_: IOException) {
        }
        try {
            out.close()
        } catch (_: IOException) {
        }
    }
}

internal class FileUhidBackend(private val path: String = "/dev/uhid") : UhidBackend {
    override fun openKeyboard(): UhidHandle? =
        open("OpenMirror Keyboard", HID_KEYBOARD_DESCRIPTOR)

    override fun openMouse(): UhidHandle? =
        open("OpenMirror Mouse", HID_MOUSE_DESCRIPTOR)

    private fun open(name: String, descriptor: ByteArray): UhidHandle? {
        var out: RandomAccessFile? = null
        return try {
            val stream = RandomAccessFile(path, "rw")
            out = stream
            stream.write(encodeUhidCreate2(name, descriptor))
            FileUhidHandle(stream)
        } catch (_: Exception) {
            try {
                out?.close()
            } catch (_: IOException) {
            }
            null
        }
    }
}

/** Process-wide helper UHID state; only the shell-UID helper touches it. */
internal object UhidInput {
    private val controller = UhidController(FileUhidBackend())

    @Synchronized
    fun setMode(mode: Int): Boolean {
        if (mode == INPUT_MODE_UHID) return controller.enable()
        controller.disable()
        return true
    }

    fun key(keycode: Int, action: Int): Boolean = controller.key(keycode, action)

    fun mouse(dx: Int, dy: Int, buttons: Int): Boolean = controller.mouse(dx, dy, buttons)

    @Synchronized
    fun disable() {
        controller.disable()
    }
}
