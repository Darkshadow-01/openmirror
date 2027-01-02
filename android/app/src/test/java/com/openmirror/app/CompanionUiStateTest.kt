package com.openmirror.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CompanionUiStateTest {
    @Test
    fun allSecondarySectionsStartCollapsed() {
        val ui = CompanionUiState()
        CompanionSection.entries.forEach { section ->
            assertFalse(ui.isExpanded(section))
        }
    }

    @Test
    fun togglingOneSectionLeavesOthersCollapsed() {
        val ui = CompanionUiState()
        ui.toggle(CompanionSection.PERMISSIONS)
        assertTrue(ui.isExpanded(CompanionSection.PERMISSIONS))
        CompanionSection.entries
            .filter { it != CompanionSection.PERMISSIONS }
            .forEach { assertFalse(ui.isExpanded(it)) }
    }

    @Test
    fun togglingSectionTwiceCollapsesItAgain() {
        val ui = CompanionUiState()
        ui.toggle(CompanionSection.TRUSTED_HOSTS)
        ui.toggle(CompanionSection.TRUSTED_HOSTS)
        assertFalse(ui.isExpanded(CompanionSection.TRUSTED_HOSTS))
    }
}
