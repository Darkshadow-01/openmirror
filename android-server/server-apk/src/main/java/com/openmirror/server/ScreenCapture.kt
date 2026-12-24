package com.openmirror.server

import android.app.Application
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.os.Handler
import android.os.Looper
import android.util.Log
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
    private val width: Int,
    private val height: Int,
    private val densityDpi: Int,
    private val onProjectionStopped: () -> Unit,
) {
    private val virtualDisplays = ConcurrentHashMap<H264Encoder, VirtualDisplay>()
    private val handler = Handler(Looper.getMainLooper())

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
        Log.i(TAG, "VirtualDisplay x${encoders.size}: source ${width}x${height} dpi=$densityDpi")
        mediaProjection.registerCallback(projectionCallback, handler)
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

    fun stop() {
        releaseDisplays()
        mediaProjection.stop()
    }

    private fun releaseDisplays() {
        for (display in virtualDisplays.values) display.release()
        virtualDisplays.clear()
        mediaProjection.unregisterCallback(projectionCallback)
    }

    companion object {
        private const val TAG = "OpenMirrorCapture"
    }
}
