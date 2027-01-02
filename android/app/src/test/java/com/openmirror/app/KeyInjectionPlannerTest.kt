package com.openmirror.app

import com.openmirror.protocol.KeyAction
import com.openmirror.protocol.KeyEvent
import org.junit.Assert.assertEquals
import org.junit.Test

class KeyInjectionPlannerTest {
    private fun key(
        keycode: Int,
        action: KeyAction = KeyAction.DOWN,
        character: String? = null,
        modifiers: Int = 0,
    ) = KeyEvent(keycode, action, character, modifiers)

    private fun editable(
        text: String,
        start: Int = text.length,
        end: Int = start,
    ) = EditableTextState(text, start, end)

    @Test
    fun upEventAndDuplicateTextAreIgnoredSoTextIsNeverAppliedTwice() {
        val state = editable("ab")
        assertEquals(
            KeyInjectionPlan.Ignore,
            KeyInjectionPlanner.plan(key(0, KeyAction.UP, "c"), state, false),
        )
        assertEquals(
            KeyInjectionPlan.SetText("abc", 3, 3),
            KeyInjectionPlanner.plan(key(0, KeyAction.DOWN, "c"), state, false),
        )
    }

    @Test
    fun characterReplacesSelectionAndNonEditableIgnoresText() {
        assertEquals(
            KeyInjectionPlan.SetText("axc", 2, 2),
            KeyInjectionPlanner.plan(key(0, character = "x"), editable("abc", 1, 2), false),
        )
        assertEquals(
            KeyInjectionPlan.Ignore,
            KeyInjectionPlanner.plan(key(0, character = "x"), null, false),
        )
        // Ctrl/Alt/Meta modifiers never insert their letter as text.
        assertEquals(
            KeyInjectionPlan.Ignore,
            KeyInjectionPlanner.plan(
                key(30, character = "b", modifiers = KeyInjectionPlanner.MODIFIER_ALT),
                editable("a"),
                false,
            ),
        )
    }

    @Test
    fun editableEnterBackspaceDeleteTabAndSelectionEditing() {
        assertEquals(
            KeyInjectionPlan.ImeEnter,
            KeyInjectionPlanner.plan(key(66), editable("ab"), true),
        )
        assertEquals(
            KeyInjectionPlan.SetText("ab\n", 3, 3),
            KeyInjectionPlanner.plan(key(66), editable("ab"), false),
        )
        assertEquals(
            KeyInjectionPlan.SetText("ac", 1, 1),
            KeyInjectionPlanner.plan(key(67), editable("abc", 2, 2), false),
        )
        assertEquals(
            KeyInjectionPlan.SetText("ac", 1, 1),
            KeyInjectionPlanner.plan(key(112), editable("abc", 1, 1), false),
        )
        assertEquals(
            KeyInjectionPlan.SetText("a\tbc", 2, 2),
            KeyInjectionPlanner.plan(key(61), editable("abc", 1, 1), false),
        )
        // Deleting a surrogate pair removes the whole code point.
        assertEquals(
            KeyInjectionPlan.SetText("a", 1, 1),
            KeyInjectionPlanner.plan(key(67), editable("a\uD83D\uDE00"), false),
        )
    }

    @Test
    fun arrowsShiftSelectionHomeAndEndEditFocusedNode() {
        assertEquals(
            KeyInjectionPlan.SetText("aXbc", 2, 2),
            KeyInjectionPlanner.plan(key(0, character = "X"), editable("abc", 1, 1), false),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(1, 1),
            KeyInjectionPlanner.plan(key(21), editable("abc", 2, 2), false),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(1, 2),
            KeyInjectionPlanner.plan(
                key(21, modifiers = KeyInjectionPlanner.MODIFIER_SHIFT),
                editable("abc", 2, 2),
                false,
            ),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(6, 6),
            KeyInjectionPlanner.plan(key(122), editable("first\nsecond", 9, 9), false),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(12, 12),
            KeyInjectionPlanner.plan(key(123), editable("first\nsecond", 9, 9), false),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(9, 12),
            KeyInjectionPlanner.plan(
                key(123, modifiers = KeyInjectionPlanner.MODIFIER_SHIFT),
                editable("first\nsecond", 9, 9),
                false,
            ),
        )
    }

    @Test
    fun editableUpDownAndPageKeysMoveCaretAndExtendSelectionByLine() {
        val text = "first\nsecond\nthird"
        // Caret at offset 3 of line 2 ("second": 6 + 3 = 9) moves one line up to offset 3.
        assertEquals(
            KeyInjectionPlan.SetSelection(3, 3),
            KeyInjectionPlanner.plan(key(19), editable(text, 9, 9), false),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(16, 16),
            KeyInjectionPlanner.plan(key(20), editable(text, 9, 9), false),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(3, 9),
            KeyInjectionPlanner.plan(
                key(19, modifiers = KeyInjectionPlanner.MODIFIER_SHIFT),
                editable(text, 9, 9),
                false,
            ),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(9, 16),
            KeyInjectionPlanner.plan(
                key(20, modifiers = KeyInjectionPlanner.MODIFIER_SHIFT),
                editable(text, 9, 9),
                false,
            ),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(2, 2),
            KeyInjectionPlanner.plan(key(92), editable(text, 15, 15), false),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(15, 15),
            KeyInjectionPlanner.plan(key(93), editable(text, 8, 8), false),
        )
        // PageUp/PageDown clamp to the first/last line even when the document is short.
        assertEquals(
            KeyInjectionPlan.SetSelection(4, 4),
            KeyInjectionPlanner.plan(key(92), editable(text, 17, 17), false),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(14, 14),
            KeyInjectionPlanner.plan(key(93), editable(text, 1, 1), false),
        )
    }

    @Test
    fun modifiersSelectAllAndRequestClipboardNodeActions() {
        assertEquals(
            KeyInjectionPlan.SetSelection(0, 5),
            KeyInjectionPlanner.plan(
                key(29, modifiers = KeyInjectionPlanner.MODIFIER_CTRL),
                editable("hello"),
                false,
            ),
        )
        assertEquals(
            KeyInjectionPlan.SetSelection(0, 5),
            KeyInjectionPlanner.plan(
                key(0, character = "a", modifiers = KeyInjectionPlanner.MODIFIER_CTRL),
                editable("hello"),
                false,
            ),
        )
        assertEquals(
            KeyInjectionPlan.PerformNodeAction(NodeAction.COPY),
            KeyInjectionPlanner.plan(
                key(31, modifiers = KeyInjectionPlanner.MODIFIER_CTRL),
                editable("hello"),
                false,
            ),
        )
        assertEquals(
            KeyInjectionPlan.PerformNodeAction(NodeAction.CUT),
            KeyInjectionPlanner.plan(
                key(52, modifiers = KeyInjectionPlanner.MODIFIER_CTRL),
                null,
                false,
            ),
        )
        assertEquals(
            KeyInjectionPlan.PerformNodeAction(NodeAction.PASTE),
            KeyInjectionPlanner.plan(
                key(50, modifiers = KeyInjectionPlanner.MODIFIER_CTRL),
                editable("hello"),
                false,
            ),
        )
        assertEquals(
            KeyInjectionPlan.Ignore,
            KeyInjectionPlanner.plan(
                key(29, modifiers = KeyInjectionPlanner.MODIFIER_CTRL),
                null,
                false,
            ),
        )
    }

    @Test
    fun nonEditableArrowsAndPageKeysUseNodeScrolling() {
        assertEquals(
            KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_BACKWARD),
            KeyInjectionPlanner.plan(key(19), null, false),
        )
        assertEquals(
            KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_FORWARD),
            KeyInjectionPlanner.plan(key(20), null, false),
        )
        assertEquals(
            KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_LEFT),
            KeyInjectionPlanner.plan(key(21), null, false),
        )
        assertEquals(
            KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_RIGHT),
            KeyInjectionPlanner.plan(key(22), null, false),
        )
        assertEquals(
            KeyInjectionPlan.PerformNodeAction(NodeAction.SCROLL_FORWARD),
            KeyInjectionPlanner.plan(key(93), null, false),
        )
        assertEquals(
            KeyInjectionPlan.Ignore,
            KeyInjectionPlanner.plan(key(122), null, false),
        )
    }
}
