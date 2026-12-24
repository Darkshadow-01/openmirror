package com.openmirror.server

import android.app.Application
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.os.Handler
import android.os.Looper
import android.util.DisplayMetrics
import android.util.Log
import android.view.Display
import android.view.Surface

/**
 * Manages the MediaProjection + VirtualDisplay capture pipeline.
 * Feeds frames to the separate USB and LAN encoders via their input surfaces.
 */
class ScreenCapture(
    private val app: Application,
    private val mediaProjection: MediaProjection,
    private val encoders: List<H264Encoder>,
    width: Int,
    height: Int,
    private val densityDpi: Int,
    private val onProjectionStopped: () -> Unit,
) {
    private var width = evenDimension(width)
    private var height = evenDimension(height)
    private var started = false
    private var displayListenerRegistered = false
    private val virtualDisplays = mutableListOf<VirtualDisplay>()
    private val displayManager = app.getSystemService(DisplayManager::class.java)
    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) {}
        override fun onDisplayRemoved(displayId: Int) {}

        override fun onDisplayChanged(displayId: Int) {
            if (displayId != Display.DEFAULT_DISPLAY) return
            val metrics = DisplayMetrics()
            @Suppress("DEPRECATION")
            displayManager.getDisplay(Display.DEFAULT_DISPLAY)?.getRealMetrics(metrics) ?: return
            if (metrics.widthPixels > 0 && metrics.heightPixels > 0) {
                resize(metrics.widthPixels, metrics.heightPixels)
            }
        }
    }

    // API 34+ throws unless a callback is registered before createVirtualDisplay();
    // it also delivers projection-state changes (system "Stop sharing" / revocation).
    private val projectionCallback = object : MediaProjection.Callback() {
        override fun onStop() {
            Log.i(TAG, "projection stopped, releasing virtual displays")
            releaseDisplays()
            onProjectionStopped()
        }
    }

    @Synchronized
    fun start() {
        if (started) return
        started = true
        Log.i(TAG, "VirtualDisplay x${encoders.size}: ${width}x${height} dpi=$densityDpi")
        val handler = Handler(Looper.getMainLooper())
        mediaProjection.registerCallback(projectionCallback, handler)
        displayManager.registerDisplayListener(displayListener, handler)
        displayListenerRegistered = true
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

    @Synchronized
    fun stop() {
        started = false
        releaseDisplays()
        mediaProjection.stop()
    }

    /**
     * Reconfigure every encoder and virtual display in place after a physical
     * display rotation swaps the capture dimensions.
     */
    @Synchronized
    fun resize(newWidth: Int, newHeight: Int) {
        if (!started) return
        val w = evenDimension(newWidth)
        val h = evenDimension(newHeight)
        if (w == width && h == height) return
        width = w
        height = h
        Log.i(TAG, "display resized: ${w}x${h} dpi=$densityDpi")
        for ((index, encoder) in encoders.withIndex()) {
            encoder.reconfigure(width, height)
            val display = virtualDisplays.getOrNull(index) ?: continue
            display.resize(width, height, densityDpi)
            display.setSurface(encoder.encoderSurface)
        }
    }

    @Synchronized
    private fun releaseDisplays() {
        for (display in virtualDisplays) display.release()
        virtualDisplays.clear()
        if (displayListenerRegistered) {
            displayManager.unregisterDisplayListener(displayListener)
            displayListenerRegistered = false
        }
        try {
            mediaProjection.unregisterCallback(projectionCallback)
        } catch (_: Exception) {}
    }

    companion object {
        private const val TAG = "OpenMirrorCapture"
    }
}
