package com.openmirror.server

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.util.Log
import android.view.Surface
import java.util.concurrent.atomic.AtomicLong

class H264Encoder(
    width: Int,
    height: Int,
    bitrateKbps: Int = 20_000,
    private val frameRate: Int = 60,
    private val keyframeIntervalUs: Long = 500_000,
) {
    private var width: Int = evenDimension(width)
    private var height: Int = evenDimension(height)
    @Volatile private var currentBitrateKbps: Int =
        bitrateKbps.coerceIn(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS)
    @Volatile private var codec: MediaCodec? = null
    private var _encoderSurface: Surface? = null
    private val seqNum = AtomicLong(0)
    @Volatile private var codecConfig: ByteArray? = null

    val encoderSurface: Surface
        get() = checkNotNull(_encoderSurface) { "encoder not configured" }

    @Synchronized
    fun start() {
        if (codec != null) return
        startCodec()
    }

    private fun startCodec() {
        val codecWidth = width
        val codecHeight = height
        codecConfig = null
        val format = MediaFormat.createVideoFormat("video/avc", codecWidth, codecHeight).apply {
            setInteger(MediaFormat.KEY_BIT_RATE, currentBitrateKbps * 1000)
            setInteger(MediaFormat.KEY_FRAME_RATE, frameRate)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            setInteger(MediaFormat.KEY_COLOR_FORMAT,
                MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BITRATE_MODE,
                MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR)
            setInteger("max-bframes", 0)
            // ponytail: realtime priority for low latency
            setInteger(MediaFormat.KEY_PRIORITY, 0)  // REALTIME_PRIORITY
            setInteger("low-latency", 1)
        }

        MediaCodec.createEncoderByType("video/avc").also { c ->
            c.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            _encoderSurface = c.createInputSurface()
            c.setCallback(object : MediaCodec.Callback() {
                private var lastKeyframeRequest = 0L

                override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {}

                override fun onOutputBufferAvailable(
                    codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo,
                ) {
                    // A reconfigure replaced this codec: drop stale output.
                    if (codec !== this@H264Encoder.codec) {
                        try {
                            codec.releaseOutputBuffer(index, false)
                        } catch (_: Exception) {}
                        return
                    }
                    // Copy data and release buffer BEFORE callback to avoid
                    // blocking the MediaCodec thread on socket writes.
                    val output = codec.getOutputBuffer(index) ?: return
                    if (info.size > 0) {
                        val isConfig =
                            info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
                        val isKeyframe =
                            info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                        val data = ByteArray(info.size).also { output.get(it) }
                        codec.releaseOutputBuffer(index, false)
                        // Capture codec config (SPS/PPS) sent as separate buffer
                        if (isConfig) {
                            codecConfig = data
                            Log.i(TAG, "Captured codec config from buffer: ${data.size} bytes")
                            return  // Don't send config-only buffer to desktop
                        }
                        val seq = seqNum.incrementAndGet()
                        val ts = info.presentationTimeUs
                        // Prepend codec config (SPS/PPS) to keyframes so decoder
                        // can initialize — many devices send SPS/PPS separately.
                        val finalData = if (isKeyframe) {
                            val cfg = codecConfig
                            if (cfg != null) cfg + data else data
                        } else {
                            data
                        }
                        onEncodedFrame?.invoke(seq, ts, codecWidth, codecHeight, isKeyframe, finalData)
                    } else {
                        codec.releaseOutputBuffer(index, false)
                    }
                    val now = System.nanoTime() / 1000
                    if (now - lastKeyframeRequest >= keyframeIntervalUs) {
                        requestKeyFrame()
                        lastKeyframeRequest = now
                    }
                }

                override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
                    onEncoderError?.invoke(e)
                }

                override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
                    // Capture SPS/PPS from codec-specific data
                    val csd0 = format.getByteBuffer("csd-0")  // SPS
                    val csd1 = format.getByteBuffer("csd-1")  // PPS
                    if (csd0 != null && csd1 != null) {
                        val spsLen = csd0.remaining()
                        val ppsLen = csd1.remaining()
                        val cfg = ByteArray(spsLen + ppsLen)
                        csd0.get(cfg, 0, spsLen)
                        csd1.get(cfg, spsLen, ppsLen)
                        codecConfig = cfg
                        Log.i(TAG, "Captured codec config (SPS+PPS): ${cfg.size} bytes")
                    }
                }
            })
            codec = c
            c.start()
        }
    }

    @Synchronized
    fun stop() {
        stopCodec()
        _encoderSurface = null
    }

    /**
     * Resize the encoder for a device rotation. Preserves callbacks and the
     * current (ABR-clamped) bitrate; the next keyframe carries fresh SPS/PPS.
     */
    @Synchronized
    fun reconfigure(newWidth: Int, newHeight: Int) {
        val w = evenDimension(newWidth)
        val h = evenDimension(newHeight)
        if (w == width && h == height && codec != null) return
        stopCodec()
        width = w
        height = h
        startCodec()
    }

    private fun stopCodec() {
        val current = codec
        codec = null
        _encoderSurface = null
        current?.let {
            try {
                it.stop()
            } catch (_: Exception) {}
            try {
                it.release()
            } catch (_: Exception) {}
        }
    }

    /**
     * Live video bitrate control for a dedicated encoder instance (LAN ABR).
     * Clamped to the 1–25 Mbps wire range; applies immediately when running.
     */
    @Synchronized
    fun updateBitrateKbps(kbps: Int): Int {
        val clamped = kbps.coerceIn(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS)
        currentBitrateKbps = clamped
        codec?.let { c ->
            try {
                val bundle = android.os.Bundle()
                bundle.putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, clamped * 1000)
                c.setParameters(bundle)
            } catch (e: Exception) {
                Log.w(TAG, "bitrate update failed: ${e.javaClass.simpleName}: ${e.message}")
            }
        }
        return clamped
    }

    fun requestKeyFrame() {
        val bundle = android.os.Bundle()
        bundle.putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
        codec?.setParameters(bundle)
    }

    var onEncodedFrame: ((seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, data: ByteArray) -> Unit)? = null
    var onEncoderError: ((Exception) -> Unit)? = null

    companion object {
        private const val TAG = "OpenMirrorEncoder"
    }
}
