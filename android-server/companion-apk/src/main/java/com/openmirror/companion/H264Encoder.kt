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
 */
class H264Encoder(
    private val context: Context,
    private val resultCode: Int,
    private val data: Intent,
    private val onFrame: (ByteArray) -> Unit
) {
    private var mediaProjection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null
    private var encoder: MediaCodec? = null
    private var inputSurface: Surface? = null
    private var encodeThread: HandlerThread? = null
    private var encodeHandler: Handler? = null
    private var running = false

    private val width = 1280
    private val height = 720
    private val bitrate = 8_000_000 // 8 Mbps
    private val fps = 30

    fun start() {
        running = true

        // Set up MediaProjection
        val projectionManager = context.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        mediaProjection = projectionManager.getMediaProjection(resultCode, data)

        // Set up encoder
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

        // Set up virtual display
        virtualDisplay = mediaProjection?.createVirtualDisplay(
            "OpenMirror",
            width, height,
            context.resources.displayMetrics.densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
            inputSurface,
            null, null
        )

        // Start encoding loop
        encodeThread = HandlerThread("EncodeThread").apply { start() }
        encodeHandler = Handler(encodeThread!!.looper)

        encodeHandler?.post { encodingLoop() }

        Log.i(TAG, "Encoder started: ${width}x${height} @ ${bitrate/1000}kbps")
    }

    private fun encodingLoop() {
        val bufferInfo = MediaCodec.BufferInfo()

        while (running) {
            val encoder = encoder ?: break
            val outputIndex = encoder.dequeueOutputBuffer(bufferInfo, 10_000)

            when {
                outputIndex == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    Log.d(TAG, "Output format changed: ${encoder.outputFormat}")
                }
                outputIndex >= 0 -> {
                    val outputBuffer = encoder.getOutputBuffer(outputIndex)
                    if (outputBuffer != null && bufferInfo.size > 0) {
                        val data = ByteArray(bufferInfo.size)
                        outputBuffer.position(bufferInfo.offset)
                        outputBuffer.limit(bufferInfo.offset + bufferInfo.size)
                        outputBuffer.get(data)

                        // Only send keyframes and P-frames (skip config data)
                        if (bufferInfo.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                            onFrame(data)
                        }
                    }
                    encoder.releaseOutputBuffer(outputIndex, false)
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
            Log.d(TAG, "Bitrate updated to ${newBitrate/1000}kbps")
        }
    }

    fun stop() {
        running = false
        encodeThread?.quitSafely()
        encodeThread?.join()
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
