package com.openmirror.app

import android.accessibilityservice.AccessibilityService
import android.view.accessibility.AccessibilityEvent

// Accessibility endpoint for injecting touch/key events; transport wiring lands with the control ticket.
class ControlAccessibilityService : AccessibilityService() {
    override fun onAccessibilityEvent(event: AccessibilityEvent?) = Unit
    override fun onInterrupt() = Unit
}
