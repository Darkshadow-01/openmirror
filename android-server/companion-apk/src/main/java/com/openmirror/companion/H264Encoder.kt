package com.openmirror.companion

import android.content.Context
import android.content.Intent
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface

/**
 * H.264 encoder using MediaCodec.
 * Captures screen via MediaProjection and encodes to H.264.
 *
 * @param width  Capture resolution width (default 720p)
 * @param height Capture resolution height (default 720p)
 * @param bitrate Initial bitrate in bps (default 8 Mbps, adjust via [updateBitrate])
 * @param fps    Target frames per second
 */
class H264Encoder(
    private val context: Context,
    private val resultCode: Int,
    private val data: Intent,
    private val onFrame: (ByteArray, Int, Int, Boolean, Long) -> Unit,
    private val width: Int = 1280,
    private val height: Int = 720,
    private val bitrate: Int = 8_000_000,
    private val fps: Int = 30,
) {
    private var mediaProjection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null
    private var encoder: MediaCodec? = null
    private var inputSurface: Surface? = null
    private var encodeThread: HandlerThread? = null
    private var encodeHandler: Handler? = null
    @Volatile private var running = false

    fun start() {
        running = true

        val projectionManager = context.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        mediaProjection = projectionManager.getMediaProjection(resultCode, data)

        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 1000)
        }

        encoder = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        encoder?.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        inputSurface = encoder?.createInputSurface()
        encoder?.start()

        virtualDisplay = mediaProjection?.createVirtualDisplay(
            "OpenMirror",
            width, height,
            context.resources.displayMetrics.densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
            inputSurface,
            null, null
        )

        encodeThread = HandlerThread("EncodeThread").apply { start() }
        encodeHandler = Handler(encodeThread!!.looper)
        encodeHandler?.post { encodingLoop() }

        Log.i(TAG, "Encoder started: ${width}x${height} @ ${bitrate / 1000}kbps")
    }

    private fun encodingLoop() {
        val bufferInfo = MediaCodec.BufferInfo()

        while (running) {
            val enc = encoder ?: break
            val outputIndex = enc.dequeueOutputBuffer(bufferInfo, 10_000)

            when {
                outputIndex == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    Log.d(TAG, "Output format changed: ${enc.outputFormat}")
                }
                outputIndex >= 0 -> {
                    val outputBuffer = enc.getOutputBuffer(outputIndex)
                    if (outputBuffer != null && bufferInfo.size > 0) {
                        val data = ByteArray(bufferInfo.size)
                        outputBuffer.position(bufferInfo.offset)
                        outputBuffer.limit(bufferInfo.offset + bufferInfo.size)
                        outputBuffer.get(data)

                        if (bufferInfo.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                            val isKeyframe = (bufferInfo.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0
                            val timestampUs = bufferInfo.presentationTimeUs
                            onFrame(data, width, height, isKeyframe, timestampUs)
                        }
                    }
                    enc.releaseOutputBuffer(outputIndex, false)
                }
            }
        }
    }

    fun updateBitrate(newBitrate: Int) {
        encoder?.let { enc ->
            val params = android.os.Bundle().apply {
                putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, newBitrate)
            }
            enc.setParameters(params)
            Log.d(TAG, "Bitrate updated to ${newBitrate / 1000}kbps")
        }
    }

    fun stop() {
        running = false
        encodeThread?.quitSafely()
        try { encodeThread?.join(1000) } catch (_: InterruptedException) {}
        virtualDisplay?.release()
        encoder?.stop()
        encoder?.release()
        mediaProjection?.stop()
        Log.i(TAG, "Encoder stopped")
    }

    companion object {
        private const val TAG = "H264Encoder"
    }
}
