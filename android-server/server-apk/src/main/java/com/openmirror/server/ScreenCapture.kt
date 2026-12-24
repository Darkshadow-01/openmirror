package com.openmirror.server

import android.app.Application
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Surface

/**
 * Manages the MediaProjection + VirtualDisplay capture pipeline.
 * Feeds frames to the separate USB and LAN encoders via their input surfaces.
 */
class ScreenCapture(
    private val app: Application,
    private val mediaProjection: MediaProjection,
    private val encoders: List<H264Encoder>,
    private val width: Int,
    private val height: Int,
    private val densityDpi: Int,
    private val onProjectionStopped: () -> Unit,
) {
    private val virtualDisplays = mutableListOf<VirtualDisplay>()

    // API 34+ throws unless a callback is registered before createVirtualDisplay();
    // it also delivers projection-state changes (system "Stop sharing" / revocation).
    private val projectionCallback = object : MediaProjection.Callback() {
        override fun onStop() {
            Log.i(TAG, "projection stopped, releasing virtual displays")
            releaseDisplays()
            onProjectionStopped()
        }
    }

    fun start() {
        Log.i(TAG, "VirtualDisplay x${encoders.size}: ${width}x${height} dpi=$densityDpi")
        mediaProjection.registerCallback(projectionCallback, Handler(Looper.getMainLooper()))
        val handler = Handler(Looper.getMainLooper())
        for (encoder in encoders) {
            virtualDisplays += mediaProjection.createVirtualDisplay(
                "OpenMirrorCapture",
                width, height, densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR or
                    DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC,
                encoder.encoderSurface,
                null, // callback
                handler,
            )
        }
    }

    fun stop() {
        releaseDisplays()
        mediaProjection.stop()
    }

    private fun releaseDisplays() {
        for (display in virtualDisplays) display.release()
        virtualDisplays.clear()
        mediaProjection.unregisterCallback(projectionCallback)
    }

    companion object {
        private const val TAG = "OpenMirrorCapture"
    }
}
