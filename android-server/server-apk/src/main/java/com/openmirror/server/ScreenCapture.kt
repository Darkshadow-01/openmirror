package com.openmirror.server

import android.app.Application
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Handler
import android.os.Looper
import android.util.DisplayMetrics
import android.view.WindowManager
import android.view.Surface

/**
 * Manages the MediaProjection + VirtualDisplay capture pipeline.
 * Feeds frames to H264Encoder via Surface.
 */
class ScreenCapture(
    private val app: Application,
    private val mediaProjection: MediaProjection,
    private val encoder: H264Encoder,
) {
    private var virtualDisplay: VirtualDisplay? = null

    fun start() {
        val wm = app.getSystemService(Application.WINDOW_SERVICE) as WindowManager
        val metrics = DisplayMetrics()
        wm.defaultDisplay.getRealMetrics(metrics)
        val densityDpi = metrics.densityDpi
        val width = metrics.widthPixels
        val height = metrics.heightPixels

        virtualDisplay = mediaProjection.createVirtualDisplay(
            "OpenMirrorCapture",
            width, height, densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC
                    or DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY
                    or DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
            encoder.encoderSurface,
            null, // callback
            Handler(Looper.getMainLooper()),
        )
    }

    fun stop() {
        virtualDisplay?.release()
        virtualDisplay = null
    }
}
