package com.openmirror.server

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.util.Log
import android.view.Surface
import java.util.concurrent.atomic.AtomicLong

internal class H264Encoder(
    width: Int,
    height: Int,
    bitrateKbps: Int = 20_000,
    frameRate: Int = 60,
    private val keyframeIntervalUs: Long = 500_000,
    codec: Int = VIDEO_CODEC_H264,
    private val profiles: List<VideoEncoderProfile> = emptyList(),
) {
    private var sourceWidth = width
    private var sourceHeight = height
    private val initialCodec = if (validVideoCodec(codec)) codec else VIDEO_CODEC_H264
    private val effectiveProfiles = if (profiles.isNotEmpty()) {
        profiles
    } else {
        listOf(DEFAULT_H264_PROFILE)
    }

    @Volatile
    private var plan: VideoEncodingPlan = VideoEncodingPlan(
        codec = initialCodec,
        width = width,
        height = height,
        frameRate = frameRate.coerceIn(1, VIDEO_MAX_FPS),
        bitrateKbps = bitrateKbps.coerceIn(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS),
    )
    @Volatile
    private var currentProfile: VideoEncoderProfile? = null
    private var pendingSettings: VideoSettings? = null
    private var mediaCodec: MediaCodec? = null
    private var _encoderSurface: Surface? = null
    private val seqNum = AtomicLong(0)
    private var codecConfig: ByteArray? = null

    /** Actual codec currently encoded (after any hardware fallback). */
    val codec: Int
        get() = plan.codec
    val width: Int
        get() = plan.width
    val height: Int
        get() = plan.height
    val frameRate: Int
        get() = plan.frameRate
    val bitrateKbps: Int
        get() = plan.bitrateKbps

    val encoderSurface: Surface
        get() = checkNotNull(_encoderSurface) { "encoder not configured" }

    var onSurfaceChanged: ((width: Int, height: Int) -> Unit)? = null

    @Synchronized
    fun start(): Boolean {
        if (mediaCodec != null) return true
        val pending = pendingSettings
        val candidates = if (pending != null) {
            buildList {
                planVideoSettings(sourceWidth, sourceHeight, pending, effectiveProfiles)?.let(::add)
                if (pending.codec != VIDEO_CODEC_H264) {
                    fallbackVideoPlan(
                        sourceWidth,
                        sourceHeight,
                        pending,
                        VIDEO_CODEC_H264,
                        effectiveProfiles,
                    )?.let(::add)
                }
            }.distinct()
        } else {
            buildList {
                initialVideoPlan(
                    sourceWidth,
                    sourceHeight,
                    plan.codec,
                    plan.frameRate,
                    plan.bitrateKbps,
                    effectiveProfiles,
                )?.let(::add)
                if (plan.codec != VIDEO_CODEC_H264) {
                    initialVideoPlan(
                        sourceWidth,
                        sourceHeight,
                        VIDEO_CODEC_H264,
                        plan.frameRate,
                        plan.bitrateKbps,
                        effectiveProfiles,
                    )?.let(::add)
                }
            }.distinct()
        }
        for (candidate in candidates) {
            val profile = effectiveProfiles.firstOrNull { it.codec == candidate.codec } ?: continue
            if (startCodec(candidate, profile)) {
                pendingSettings = null
                return true
            }
        }
        onEncoderError?.invoke(IllegalStateException("no supported video encoder could start"))
        return false
    }

    private fun startCodec(candidate: VideoEncodingPlan, profile: VideoEncoderProfile): Boolean {
        val mime = profile.mimeType.ifBlank { videoMimeType(candidate.codec) ?: return false }
        var created: MediaCodec? = null
        try {
            val format = MediaFormat.createVideoFormat(mime, candidate.width, candidate.height).apply {
                setInteger(MediaFormat.KEY_BIT_RATE, candidate.bitrateKbps * 1000)
                setInteger(MediaFormat.KEY_FRAME_RATE, candidate.frameRate)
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

            val newCodec = if (profile.name.isNotBlank()) {
                MediaCodec.createByCodecName(profile.name)
            } else {
                MediaCodec.createEncoderByType(mime)
            }
            created = newCodec
            newCodec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val surface = newCodec.createInputSurface()
            codecConfig = null
            val frameWidth = candidate.width
            val frameHeight = candidate.height
            newCodec.setCallback(object : MediaCodec.Callback() {
                private var lastKeyframeRequest = 0L

                override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {}

                override fun onOutputBufferAvailable(
                    codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo,
                ) {
                    // A reconfigure replaced this codec: drop stale output.
                    if (codec !== this@H264Encoder.mediaCodec) {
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
                        onEncodedFrame?.invoke(
                            seq, ts, frameWidth, frameHeight, isKeyframe, finalData, candidate.codec,
                        )
                    } else {
                        codec.releaseOutputBuffer(index, false)
                    }
                    val now = System.nanoTime() / 1000
                    if (now - lastKeyframeRequest >= keyframeIntervalUs) {
                        requestKeyFrame(codec)
                        lastKeyframeRequest = now
                    }
                }

                override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
                    if (codec !== this@H264Encoder.mediaCodec) return
                    onEncoderError?.invoke(e)
                }

                override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
                    if (codec !== this@H264Encoder.mediaCodec) return
                    // H.264 delivers SPS/PPS as csd-0/csd-1; HEVC VPS/SPS/PPS is
                    // commonly combined in csd-0 only, so accept any CSD buffers.
                    val buffers = listOf("csd-0", "csd-1", "csd-2")
                        .mapNotNull { format.getByteBuffer(it) }
                    if (buffers.isNotEmpty()) {
                        val cfg = ByteArray(buffers.sumOf { it.remaining() })
                        var offset = 0
                        for (buffer in buffers) {
                            val len = buffer.remaining()
                            buffer.get(cfg, offset, len)
                            offset += len
                        }
                        codecConfig = cfg
                        Log.i(TAG, "Captured codec config: ${cfg.size} bytes")
                    }
                }
            })
            newCodec.start()
            mediaCodec = newCodec
            _encoderSurface = surface
            plan = candidate
            currentProfile = profile
            return true
        } catch (e: Exception) {
            Log.w(
                TAG,
                "encoder start failed codec=${candidate.codec} " +
                    "${candidate.width}x${candidate.height}@${candidate.frameRate}: " +
                    "${e.javaClass.simpleName}: ${e.message}",
            )
            try { created?.stop() } catch (_: Exception) {}
            try { created?.release() } catch (_: Exception) {}
            return false
        }
    }

    /**
     * Resize the encoder for a device rotation. Preserves callbacks and the
     * current (ABR-clamped) bitrate; the next keyframe carries fresh SPS/PPS.
     */
    @Synchronized
    fun reconfigure(newWidth: Int, newHeight: Int) {
        val w = evenDimension(newWidth)
        val h = evenDimension(newHeight)
        if (w == sourceWidth && h == sourceHeight && mediaCodec != null) return
        sourceWidth = w
        sourceHeight = h
        releaseCodec()
        if (start()) {
            onSurfaceChanged?.invoke(plan.width, plan.height)
        }
    }

    @Synchronized
    fun stop() {
        releaseCodec()
        currentProfile = null
        pendingSettings = null
    }

    private fun releaseCodec() {
        mediaCodec?.let { c ->
            try { c.stop() } catch (_: Exception) {}
            try { c.release() } catch (_: Exception) {}
        }
        mediaCodec = null
        _encoderSurface = null
        codecConfig = null
    }

    /**
     * Live video bitrate control for a dedicated encoder instance (LAN ABR).
     * Clamped to the 1–25 Mbps wire/profile range and applied immediately
     * through MediaCodec setParameters when running.
     */
    @Synchronized
    fun updateBitrateKbps(kbps: Int): Int {
        val profile = currentProfile
        val min = maxOf(ABR_MIN_BITRATE_KBPS, profile?.minBitrateKbps ?: ABR_MIN_BITRATE_KBPS)
        val max = minOf(ABR_MAX_BITRATE_KBPS, profile?.maxBitrateKbps ?: ABR_MAX_BITRATE_KBPS)
        val clamped = kbps.coerceIn(min, max)
        if (setMediaCodecBitrate(clamped)) {
            plan = plan.copy(bitrateKbps = clamped)
            pendingSettings = pendingSettings?.copy(bitrateKbps = clamped)
        }
        return clamped
    }

    /** Returns false if a running MediaCodec rejects the live parameter update. */
    private fun setMediaCodecBitrate(kbps: Int): Boolean {
        val c = mediaCodec ?: return true
        return try {
            val bundle = android.os.Bundle()
            bundle.putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, kbps * 1000)
            c.setParameters(bundle)
            true
        } catch (e: Exception) {
            Log.w(TAG, "bitrate update failed: ${e.javaClass.simpleName}: ${e.message}")
            false
        }
    }

    /**
     * Validate and apply desktop `VideoSettings`. Bitrate-only changes are live;
     * codec/resolution/FPS changes restart MediaCodec and rebuild the input
     * surface (reported through [onSurfaceChanged]). Invalid or unsupported
     * settings fail closed without changing the running encoder.
     */
    @Synchronized
    fun applyVideoSettings(settings: VideoSettings): Boolean {
        if (!validVideoSettings(settings)) return false
        val candidate = planVideoSettings(sourceWidth, sourceHeight, settings, effectiveProfiles)
            ?: return false
        if (mediaCodec == null) {
            plan = candidate
            currentProfile = effectiveProfiles.firstOrNull { it.codec == candidate.codec }
            pendingSettings = settings
            return true
        }
        if (candidate == plan) return true
        if (candidate.codec == plan.codec &&
            candidate.width == plan.width &&
            candidate.height == plan.height &&
            candidate.frameRate == plan.frameRate
        ) {
            if (!setMediaCodecBitrate(candidate.bitrateKbps)) return false
            plan = plan.copy(bitrateKbps = candidate.bitrateKbps)
            return true
        }

        val previousPlan = plan
        if (restartWith(candidate)) return true
        if (candidate.codec != VIDEO_CODEC_H264) {
            val fallback = fallbackVideoPlan(
                sourceWidth,
                sourceHeight,
                settings,
                VIDEO_CODEC_H264,
                effectiveProfiles,
            )
            if (fallback != null && restartWith(fallback)) return true
        }
        if (!restartWith(previousPlan)) {
            onEncoderError?.invoke(
                IllegalStateException("failed to restore video encoder after rejected settings")
            )
        }
        return false
    }

    private fun restartWith(candidate: VideoEncodingPlan): Boolean {
        val profile = effectiveProfiles.firstOrNull { it.codec == candidate.codec } ?: return false
        releaseCodec()
        val started = startCodec(candidate, profile)
        if (started) {
            onSurfaceChanged?.invoke(candidate.width, candidate.height)
            return true
        }
        // Caller restores the previous plan.
        return false
    }

    private fun requestKeyFrame(codec: MediaCodec) {
        try {
            val bundle = android.os.Bundle()
            bundle.putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
            codec.setParameters(bundle)
        } catch (e: Exception) {
            Log.w(TAG, "keyframe request failed: ${e.javaClass.simpleName}: ${e.message}")
        }
    }

    fun requestKeyFrame() {
        val c = mediaCodec ?: return
        requestKeyFrame(c)
    }

    var onEncodedFrame: ((seq: Long, ts: Long, w: Int, h: Int, keyframe: Boolean, data: ByteArray, codec: Int) -> Unit)? = null
    var onEncoderError: ((Exception) -> Unit)? = null

    companion object {
        private const val TAG = "OpenMirrorEncoder"
        private val DEFAULT_H264_PROFILE = VideoEncoderProfile(
            codec = VIDEO_CODEC_H264,
            mimeType = MIME_VIDEO_H264,
            name = "",
            hardware = false,
            maxWidth = VIDEO_MAX_DIMENSION,
            maxHeight = VIDEO_MAX_DIMENSION,
            maxFps = VIDEO_MAX_FPS,
            minBitrateKbps = ABR_MIN_BITRATE_KBPS,
            maxBitrateKbps = ABR_MAX_BITRATE_KBPS,
        )
    }
}
