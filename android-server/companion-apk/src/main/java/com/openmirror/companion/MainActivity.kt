package com.openmirror.companion

import android.app.Activity
import android.content.Intent
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.widget.Button
import android.widget.TextView

class MainActivity : Activity() {
    private var isMirroring = false
    private lateinit var statusText: TextView
    private lateinit var toggleButton: Button

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)

        statusText = findViewById(R.id.statusText)
        toggleButton = findViewById(R.id.toggleButton)

        toggleButton.setOnClickListener {
            if (isMirroring) {
                stopMirrorService()
            } else {
                requestScreenCapture()
            }
        }

        updateUI()
    }

    private fun requestScreenCapture() {
        val projectionManager = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        startActivityForResult(projectionManager.createScreenCaptureIntent(), REQUEST_SCREEN_CAPTURE)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQUEST_SCREEN_CAPTURE && resultCode == RESULT_OK && data != null) {
            startMirrorService(data)
        }
    }

    private fun startMirrorService(data: Intent) {
        val serviceIntent = Intent(this, MirrorService::class.java).apply {
            putExtra("resultCode", resultCode)
            putExtra("data", data)
        }
        startForegroundService(serviceIntent)
        isMirroring = true
        updateUI()
    }

    private fun stopMirrorService() {
        stopService(Intent(this, MirrorService::class.java))
        isMirroring = false
        updateUI()
    }

    private fun updateUI() {
        if (isMirroring) {
            statusText.text = "Mirroring active"
            toggleButton.text = "Stop Mirroring"
        } else {
            statusText.text = "Ready to mirror"
            toggleButton.text = "Start Mirroring"
        }
    }

    companion object {
        private const val REQUEST_SCREEN_CAPTURE = 1001
    }
}
