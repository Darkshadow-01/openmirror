package com.openmirror.server

/**
 * Android KeyEvent meta-state bits accepted in ControlEvent::Key.modifiers:
 * SHIFT_ON/ALT_ON/SYM_ON/FUNCTION_ON, their left/right variants, CTRL_ON,
 * META_ON, and Caps/Num/Scroll lock bits (0x7770FF total). Unknown bits fail
 * closed.
 */
internal const val KEY_META_MASK: Int = 0x7770FF

internal fun isValidKeyModifierState(modifiers: Int): Boolean =
    modifiers and KEY_META_MASK.inv() == 0

/**
 * Derives Android KeyEvent repeatCount from the wire's repeated Key Down
 * events: the first Down for a keycode is 0, each consecutive Down for the
 * same keycode increments, and Up resets. No wire field is needed.
 */
internal class KeyRepeatTracker {
    private var lastKeycode = -1
    private var repeatCount = 0

    fun onKeyEvent(keycode: Int, action: Int): Int {
        if (action == 1) {
            if (keycode == lastKeycode) {
                lastKeycode = -1
                repeatCount = 0
            }
            return 0
        }
        if (keycode == lastKeycode) {
            repeatCount++
        } else {
            lastKeycode = keycode
            repeatCount = 0
        }
        return repeatCount
    }
}
