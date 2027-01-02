package com.openmirror.app

import com.openmirror.protocol.KeyAction
import com.openmirror.protocol.KeyEvent

enum class NodeAction {
    COPY,
    CUT,
    PASTE,
    SCROLL_FORWARD,
    SCROLL_BACKWARD,
    SCROLL_LEFT,
    SCROLL_RIGHT,
}

sealed class KeyInjectionPlan {
    data object Ignore : KeyInjectionPlan()
    data object ImeEnter : KeyInjectionPlan()
    data class SetText(
        val text: String,
        val selectionStart: Int,
        val selectionEnd: Int,
    ) : KeyInjectionPlan()
    data class SetSelection(val start: Int, val end: Int) : KeyInjectionPlan()
    data class PerformNodeAction(val action: NodeAction) : KeyInjectionPlan()
}

data class EditableTextState(
    val text: String,
    val selectionStart: Int,
    val selectionEnd: Int,
)

/**
 * Pure key/edit planning for Android Accessibility. Android has no general key-injection API,
 * so this maps supported Host key events to focused-node text edits, selection changes and
 * supported node actions/scrolls, and ignores what Accessibility cannot faithfully perform.
 */
object KeyInjectionPlanner {
    const val MODIFIER_SHIFT = 1
    const val MODIFIER_CTRL = 2
    const val MODIFIER_ALT = 4
    const val MODIFIER_META = 8

    private const val KEYCODE_A = 29
    private const val KEYCODE_C = 31
    private const val KEYCODE_V = 50
    private const val KEYCODE_X = 52
    private const val KEYCODE_ENTER = 66
    private const val KEYCODE_BACKSPACE = 67
    private const val KEYCODE_TAB = 61
    private const val KEYCODE_DEL = 112
    private const val KEYCODE_DPAD_UP = 19
    private const val KEYCODE_DPAD_DOWN = 20
    private const val KEYCODE_DPAD_LEFT = 21
    private const val KEYCODE_DPAD_RIGHT = 22
    private const val KEYCODE_PAGE_UP = 92
    private const val KEYCODE_PAGE_DOWN = 93
    private const val KEYCODE_MOVE_HOME = 122
    private const val KEYCODE_MOVE_END = 123

    private const val PAGE_LINE_COUNT = 10

    fun plan(
        key: KeyEvent,
        editable: EditableTextState?,
        imeEnterAvailable: Boolean,
    ): KeyInjectionPlan {
        // Host sends character Down + Up; only Down may mutate text or run an action.
        if (key.action != KeyAction.DOWN) return KeyInjectionPlan.Ignore
        val ctrl = key.modifiers and MODIFIER_CTRL != 0
        if (ctrl) {
            return when {
                key.keycode == KEYCODE_A || key.character?.lowercase() == "a" ->
                    editable?.let { KeyInjectionPlan.SetSelection(0, it.text.length) }
                        ?: KeyInjectionPlan.Ignore
                key.keycode == KEYCODE_C || key.character?.lowercase() == "c" ->
                    KeyInjectionPlan.PerformNodeAction(NodeAction.COPY)
                key.keycode == KEYCODE_X || key.character?.lowercase() == "x" ->
                    KeyInjectionPlan.PerformNodeAction(NodeAction.CUT)
                key.keycode == KEYCODE_V || key.character?.lowercase() == "v" ->
                    KeyInjectionPlan.PerformNodeAction(NodeAction.PASTE)
                else -> KeyInjectionPlan.Ignore
            }
        }
        if (key.modifiers and (MODIFIER_ALT or MODIFIER_META) != 0) {
            return KeyInjectionPlan.Ignore
        }
        if (editable == null) {
            return when (key.keycode) {
                KEYCODE_DPAD_UP, KEYCODE_PAGE_UP ->
                    KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_BACKWARD)
                KEYCODE_DPAD_DOWN, KEYCODE_PAGE_DOWN ->
                    KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_FORWARD)
                KEYCODE_DPAD_LEFT ->
                    KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_LEFT)
                KEYCODE_DPAD_RIGHT ->
                    KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_RIGHT)
                else -> KeyInjectionPlan.Ignore
            }
        }
        val text = editable.text
        var start = editable.selectionStart.coerceIn(0, text.length)
        var end = editable.selectionEnd.coerceIn(0, text.length)
        if (start > end) {
            val swap = start
            start = end
            end = swap
        }
        val character = key.character
        if (!character.isNullOrEmpty()) {
            return replaceRange(text, start, end, character)
        }
        val shift = key.modifiers and MODIFIER_SHIFT != 0
        return when (key.keycode) {
            KEYCODE_ENTER ->
                if (imeEnterAvailable) KeyInjectionPlan.ImeEnter
                else replaceRange(text, start, end, "\n")
            KEYCODE_BACKSPACE -> deleteBackward(text, start, end)
            KEYCODE_DEL -> deleteForward(text, start, end)
            KEYCODE_TAB -> replaceRange(text, start, end, "\t")
            KEYCODE_DPAD_LEFT -> moveCaret(text, start, end, shift, left = true)
            KEYCODE_DPAD_RIGHT -> moveCaret(text, start, end, shift, left = false)
            KEYCODE_DPAD_UP -> moveByLines(text, start, end, shift, -1)
            KEYCODE_DPAD_DOWN -> moveByLines(text, start, end, shift, 1)
            KEYCODE_PAGE_UP -> moveByLines(text, start, end, shift, -PAGE_LINE_COUNT)
            KEYCODE_PAGE_DOWN -> moveByLines(text, start, end, shift, PAGE_LINE_COUNT)
            KEYCODE_MOVE_HOME -> lineEdge(text, start, end, shift, home = true)
            KEYCODE_MOVE_END -> lineEdge(text, start, end, shift, home = false)
            else -> KeyInjectionPlan.Ignore
        }
    }

    private fun replaceRange(
        text: String,
        start: Int,
        end: Int,
        insert: String,
    ): KeyInjectionPlan.SetText {
        val updated = text.substring(0, start) + insert + text.substring(end)
        val cursor = (start + insert.length).coerceIn(0, updated.length)
        return KeyInjectionPlan.SetText(updated, cursor, cursor)
    }

    private fun deleteBackward(text: String, start: Int, end: Int): KeyInjectionPlan {
        if (start != end) return replaceRange(text, start, end, "")
        if (start == 0) return KeyInjectionPlan.SetText(text, 0, 0)
        val previous = text.offsetByCodePoints(start, -1)
        return replaceRange(text, previous, start, "")
    }

    private fun deleteForward(text: String, start: Int, end: Int): KeyInjectionPlan {
        if (start != end) return replaceRange(text, start, end, "")
        if (end >= text.length) return KeyInjectionPlan.SetText(text, end, end)
        val next = text.offsetByCodePoints(end, 1)
        return replaceRange(text, end, next, "")
    }

    private fun moveCaret(
        text: String,
        start: Int,
        end: Int,
        shift: Boolean,
        left: Boolean,
    ): KeyInjectionPlan {
        if (!shift) {
            if (start != end) {
                val target = if (left) start else end
                return KeyInjectionPlan.SetSelection(target, target)
            }
            val target = if (left) {
                if (start == 0) 0 else text.offsetByCodePoints(start, -1)
            } else {
                if (end >= text.length) text.length else text.offsetByCodePoints(end, 1)
            }
            return KeyInjectionPlan.SetSelection(target, target)
        }
        return if (left) {
            val target = if (start == 0) 0 else text.offsetByCodePoints(start, -1)
            KeyInjectionPlan.SetSelection(target, maxOf(target, end))
        } else {
            val target = if (end >= text.length) text.length else text.offsetByCodePoints(end, 1)
            KeyInjectionPlan.SetSelection(minOf(start, target), target)
        }
    }

    private fun moveByLines(
        text: String,
        start: Int,
        end: Int,
        shift: Boolean,
        deltaLines: Int,
    ): KeyInjectionPlan {
        val up = deltaLines < 0
        val cursor = if (start == end) start else if (up) start else end
        val anchor = if (start == end) cursor else if (up) end else start
        val target = moveByLines(text, cursor, deltaLines)
        if (!shift) return KeyInjectionPlan.SetSelection(target, target)
        return KeyInjectionPlan.SetSelection(minOf(anchor, target), maxOf(anchor, target))
    }

    private fun moveByLines(text: String, cursor: Int, deltaLines: Int): Int {
        val lineStarts = mutableListOf(0)
        for (i in text.indices) {
            if (text[i] == '\n') lineStarts.add(i + 1)
        }
        var line = 0
        while (line + 1 < lineStarts.size && lineStarts[line + 1] <= cursor) line++
        val lineStart = lineStarts[line]
        val column = text.codePointCount(lineStart, cursor)
        val targetLine = (line + deltaLines).coerceIn(0, lineStarts.lastIndex)
        if (targetLine == line && lineStarts.size == 1) {
            // Single-line fields have no other line; page keys jump to start/end.
            val target = if (deltaLines < 0) lineStart else text.length
            return target
        }
        val targetStart = lineStarts[targetLine]
        val targetEnd = if (targetLine < lineStarts.lastIndex) {
            lineStarts[targetLine + 1] - 1
        } else {
            text.length
        }
        val targetColumn = minOf(column, text.codePointCount(targetStart, targetEnd))
        return text.offsetByCodePoints(targetStart, targetColumn)
    }

    private fun lineEdge(
        text: String,
        start: Int,
        end: Int,
        shift: Boolean,
        home: Boolean,
    ): KeyInjectionPlan {
        val cursor = if (start == end) start else if (home) start else end
        val lineStart = if (cursor == 0) {
            0
        } else {
            val newline = text.lastIndexOf('\n', cursor - 1)
            if (newline < 0) 0 else newline + 1
        }
        val lineEnd = text.indexOf('\n', cursor).let { if (it < 0) text.length else it }
        val target = if (home) lineStart else lineEnd
        if (!shift) return KeyInjectionPlan.SetSelection(target, target)
        return if (home) {
            KeyInjectionPlan.SetSelection(minOf(target, end), maxOf(target, end))
        } else {
            KeyInjectionPlan.SetSelection(minOf(start, target), maxOf(start, target))
        }
    }
}
