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

/**
 * Manages the MediaProjection + VirtualDisplay capture pipeline.
 * A single VirtualDisplay (Android 14 allows one per projection token) feeds
 * the separate USB and LAN encoder input surfaces through SurfaceFanout.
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
    private var fanout: SurfaceFanout? = null
    private var virtualDisplay: VirtualDisplay? = null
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
    fun start(): Boolean {
        if (started) return true
        started = true
        Log.i(TAG, "VirtualDisplay x1 -> ${encoders.size} encoders: source ${width}x${height} dpi=$densityDpi")
        mediaProjection.registerCallback(projectionCallback, handler)
        displayManager.registerDisplayListener(displayListener, handler)
        displayListenerRegistered = true
        val newFanout = try {
            SurfaceFanout(width, height)
        } catch (t: Throwable) {
            Log.e(TAG, "SurfaceFanout init failed: ${t.javaClass.simpleName}: ${t.message}")
            releaseDisplays()
            started = false
            return false
        }
        var attached = 0
        for (encoder in encoders) {
            val surface = try {
                encoder.encoderSurface
            } catch (_: IllegalStateException) {
                Log.w(TAG, "skipping capture for encoder that failed to start")
                continue
            }
            if (newFanout.setTarget(encoder, surface, encoder.width, encoder.height)) {
                attached++
            }
        }
        if (attached == 0) {
            Log.w(TAG, "no encoder input surface available for capture")
            newFanout.release()
            releaseDisplays()
            started = false
            return false
        }
        fanout = newFanout
        virtualDisplay = try {
            mediaProjection.createVirtualDisplay(
                "OpenMirrorCapture",
                width, height, densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR or
                    DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC,
                newFanout.inputSurface,
                null, // callback
                handler,
            )
        } catch (t: Throwable) {
            Log.e(TAG, "createVirtualDisplay failed: ${t.javaClass.simpleName}: ${t.message}")
            null
        }
        if (virtualDisplay == null) {
            Log.w(TAG, "createVirtualDisplay returned null")
            releaseDisplays()
            started = false
            return false
        }
        return true
    }

    /** Reattach an encoder's new input surface after live settings reconfiguration. */
    fun updateSurface(encoder: H264Encoder, width: Int, height: Int) {
        handler.post {
            val f = fanout ?: return@post
            val surface = try {
                encoder.encoderSurface
            } catch (_: IllegalStateException) {
                f.removeTarget(encoder)
                return@post
            }
            if (!f.setTarget(encoder, surface, width, height)) {
                Log.w(TAG, "fanout reattach rejected encoder surface")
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
        fanout?.resize(width, height)
        virtualDisplay?.resize(width, height, densityDpi)
        for (encoder in encoders) {
            encoder.reconfigure(width, height)
            val f = fanout ?: continue
            try {
                if (!f.setTarget(encoder, encoder.encoderSurface, encoder.width, encoder.height)) {
                    Log.w(TAG, "fanout resize target rejected")
                }
            } catch (e: Exception) {
                Log.w(TAG, "fanout resize target failed: ${e.javaClass.simpleName}: ${e.message}")
            }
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
        virtualDisplay?.release()
        virtualDisplay = null
        fanout?.release()
        fanout = null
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
