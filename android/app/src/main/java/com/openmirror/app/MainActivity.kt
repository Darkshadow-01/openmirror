package com.openmirror.app

import android.app.Activity
import android.os.Bundle
import android.view.Gravity
import android.widget.TextView

// Minimal Companion shell: pair with a Host and start a Mirror Session.
class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val label = TextView(this).apply {
            text = "OpenMirror\nScan the QR on your desktop to pair"
            gravity = Gravity.CENTER
        }
        setContentView(label)
    }
}
