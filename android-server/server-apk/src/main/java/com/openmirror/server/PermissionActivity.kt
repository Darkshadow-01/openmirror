package com.openmirror.server

import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts

class PermissionActivity : ComponentActivity() {

    private var pendingStart = false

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
        Log.d(TAG, "onCreate: serviceRunning=${isMirrorServiceRunning()}")

        val layout = FrameLayout(this)
        layout.setBackgroundColor(Color.BLACK)
        setContentView(layout)

        if (isMirrorServiceRunning()) {
            Log.d(TAG, "service already running, finishing")
            finish()
            return
        }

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
