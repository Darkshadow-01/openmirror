package com.openmirror.app

enum class CompanionSection {
    PERMISSIONS,
    TRUSTED_HOSTS,
}

/** Collapsible Companion sections; all start collapsed. */
class CompanionUiState {
    private val expanded = mutableSetOf<CompanionSection>()

    fun isExpanded(section: CompanionSection): Boolean = section in expanded

    fun toggle(section: CompanionSection) {
        if (!expanded.add(section)) expanded.remove(section)
    }
}
