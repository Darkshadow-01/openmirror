package com.openmirror.server

import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts

class PermissionActivity : ComponentActivity() {

    private var projectionRequested = false
    private var injectorPort = -1
    private var injectorToken: String? = null
    private var enableLan = false

    private val notificationPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { requestAudioThenProjection() }

    // Phase 2e: AudioPlaybackCapture needs RECORD_AUDIO (API 29+). Denial
    // still starts mirroring; audio capture then logs and stays off.
    private val audioPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { startProjection() }

    private val permissionLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        Log.d(TAG, "onActivityResult: resultCode=${result.resultCode} data=${result.data != null}")
        if (result.resultCode == RESULT_OK && result.data != null) {
            val intent = Intent(this, MirrorService::class.java).apply {
                putExtra(MirrorService.EXTRA_RESULT_CODE, result.resultCode)
                putExtra(MirrorService.EXTRA_RESULT_DATA, result.data)
                // ponytail: pass display metrics from Activity context —
                // getRealMetrics in a Service can return wrong values on newer Android
                val wm = getSystemService(WINDOW_SERVICE) as android.view.WindowManager
                val m = android.util.DisplayMetrics()
                @Suppress("DEPRECATION")
                wm.defaultDisplay.getRealMetrics(m)
                putExtra(MirrorService.EXTRA_WIDTH, m.widthPixels)
                putExtra(MirrorService.EXTRA_HEIGHT, m.heightPixels)
                putExtra(MirrorService.EXTRA_DENSITY, m.densityDpi)
                putExtra(MirrorService.EXTRA_ENABLE_LAN, enableLan)
                if (injectorPort in 1..65535 && injectorToken != null) {
                    putExtra(MirrorService.EXTRA_INJECTOR_PORT, injectorPort)
                    putExtra(MirrorService.EXTRA_INJECTOR_TOKEN, injectorToken)
                }
                intent?.getStringExtra(MirrorService.EXTRA_PAIRING_URI)?.let {
                    putExtra(MirrorService.EXTRA_PAIRING_URI, it)
                }
                Log.i(TAG, "display metrics from Activity: ${m.widthPixels}x${m.heightPixels} dpi=${m.densityDpi}")
            }
            try {
                startForegroundService(intent)
                Log.d(TAG, "startForegroundService called, delaying finish")
                Handler(Looper.getMainLooper()).postDelayed({ finish() }, 3000)
            } catch (e: Exception) {
                Log.e(TAG, "startForegroundService failed", e)
                finish()
            }
        } else {
            Log.d(TAG, "permission denied or cancelled")
            finish()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        injectorPort = intent?.getIntExtra(MirrorService.EXTRA_INJECTOR_PORT, -1) ?: -1
        injectorToken = intent?.getStringExtra(MirrorService.EXTRA_INJECTOR_TOKEN)
        enableLan = intent?.getBooleanExtra(MirrorService.EXTRA_ENABLE_LAN, false) == true
        Log.d(TAG, "onCreate: serviceRunning=${isMirrorServiceRunning()}")

        val layout = FrameLayout(this)
        layout.setBackgroundColor(Color.BLACK)
        setContentView(layout)

        if (isMirrorServiceRunning()) {
            Log.d(TAG, "service already running, finishing")
            finish()
            return
        }

        // Android 13+: ask for notification permission so the SAS trust
        // prompt (a notification action) can actually be shown.
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermissionLauncher.launch(android.Manifest.permission.POST_NOTIFICATIONS)
        } else {
            requestAudioThenProjection()
        }
    }

    private fun requestAudioThenProjection() {
        if (Build.VERSION.SDK_INT >= 29 &&
            checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED
        ) {
            audioPermissionLauncher.launch(android.Manifest.permission.RECORD_AUDIO)
        } else {
            startProjection()
        }
    }

    private fun startProjection() {
        if (projectionRequested) return
        projectionRequested = true
        val mpm = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        permissionLauncher.launch(mpm.createScreenCaptureIntent())
    }

    override fun onDestroy() {
        Log.d(TAG, "onDestroy")
        super.onDestroy()
    }

    @Suppress("DEPRECATION")
    private fun isMirrorServiceRunning(): Boolean {
        val am = getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        return am.getRunningServices(Integer.MAX_VALUE)
            .any { it.service.className == MirrorService::class.java.name }
    }

    companion object {
        private const val TAG = "OpenMirrorPerm"
    }
}
