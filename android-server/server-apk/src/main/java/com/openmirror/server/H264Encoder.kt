package com.openmirror.server

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.view.Surface
import java.util.concurrent.atomic.AtomicLong

class H264Encoder(
    private val width: Int,
    private val height: Int,
    private val bitrateKbps: Int = 20_000,
    private val frameRate: Int = 60,
    private val keyframeIntervalUs: Long = 500_000,
) {
    private var codec: MediaCodec? = null
    private var _encoderSurface: Surface? = null
    private val seqNum = AtomicLong(0)

    val encoderSurface: Surface
        get() = checkNotNull(_encoderSurface) { "encoder not configured" }

    fun start() {
        val format = MediaFormat.createVideoFormat("video/avc", width, height).apply {
            setInteger(MediaFormat.KEY_BIT_RATE, bitrateKbps * 1000)
            setInteger(MediaFormat.KEY_FRAME_RATE, frameRate)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            setInteger(MediaFormat.KEY_COLOR_FORMAT,
                MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BITRATE_MODE,
                MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR)
            setInteger("max-bframes", 0)
        }

        codec = MediaCodec.createEncoderByType("video/avc").also { c ->
            c.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            _encoderSurface = c.createInputSurface()
            c.setCallback(object : MediaCodec.Callback() {
                private var lastKeyframeRequest = 0L

                override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {}

                override fun onOutputBufferAvailable(
                    codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo,
                ) {
                    // Copy data and release buffer BEFORE callback to avoid
                    // blocking the MediaCodec thread on socket writes.
                    val output = codec.getOutputBuffer(index) ?: return
                    if (info.size > 0) {
                        val isKeyframe =
                            info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                        val data = ByteArray(info.size).also { output.get(it) }
                        val seq = seqNum.incrementAndGet()
                        val ts = info.presentationTimeUs
                        codec.releaseOutputBuffer(index, false)
                        onEncodedFrame?.invoke(seq, ts, width, height, isKeyframe, data)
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

                override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {}
            })
            c.start()
        }
    }

    fun stop() {
        codec?.apply {
            stop()
            release()
        }
        codec = null
        _encoderSurface = null
    }

    fun requestKeyFrame() {
        val bundle = android.os.Bundle()
        bundle.putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
        codec?.setParameters(bundle)
    }

    var onEncodedFrame: ((seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, data: ByteArray) -> Unit)? = null
    var onEncoderError: ((Exception) -> Unit)? = null
}
