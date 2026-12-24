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
import java.util.concurrent.ConcurrentHashMap

/**
 * Manages the MediaProjection + VirtualDisplay capture pipeline.
 * Feeds frames to the separate USB and LAN encoders via their input surfaces.
 */
internal class ScreenCapture(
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
    private val virtualDisplays = ConcurrentHashMap<H264Encoder, VirtualDisplay>()
    private val handler = Handler(Looper.getMainLooper())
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
        Log.i(TAG, "VirtualDisplay x${encoders.size}: source ${width}x${height} dpi=$densityDpi")
        mediaProjection.registerCallback(projectionCallback, handler)
        displayManager.registerDisplayListener(displayListener, handler)
        displayListenerRegistered = true
        for (encoder in encoders) {
            val surface = try {
                encoder.encoderSurface
            } catch (_: IllegalStateException) {
                Log.w(TAG, "skipping capture for encoder that failed to start")
                continue
            }
            virtualDisplays[encoder] = mediaProjection.createVirtualDisplay(
                "OpenMirrorCapture",
                encoder.width, encoder.height, densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR or
                    DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC,
                surface,
                null, // callback
                handler,
            )
        }
    }

    /** Reattach an encoder's new input surface after live settings reconfiguration. */
    fun updateSurface(encoder: H264Encoder, width: Int, height: Int) {
        val display = virtualDisplays[encoder] ?: return
        handler.post {
            if (virtualDisplays[encoder] !== display) return@post
            val surface = try {
                encoder.encoderSurface
            } catch (_: IllegalStateException) {
                return@post
            }
            try {
                display.resize(width, height, densityDpi)
                display.setSurface(surface)
            } catch (e: Exception) {
                Log.w(TAG, "VirtualDisplay resize failed: ${e.javaClass.simpleName}: ${e.message}")
            }
        }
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
        for (encoder in encoders) {
            encoder.reconfigure(width, height)
            val display = virtualDisplays[encoder] ?: continue
            display.resize(width, height, densityDpi)
            display.setSurface(encoder.encoderSurface)
        }
    }

    @Synchronized
    fun stop() {
        started = false
        releaseDisplays()
        mediaProjection.stop()
    }

    @Synchronized
    private fun releaseDisplays() {
        for (display in virtualDisplays.values) display.release()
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
