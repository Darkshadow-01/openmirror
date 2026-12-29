package com.openmirror.server

import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.os.Build
import android.util.Log

/**
 * Runtime hardware encoder probe (#100). Only encoders that accept surface
 * input are reported; H.265 requires a hardware encoder, while H.264 keeps a
 * software fallback if no hardware H.264 is exposed.
 */
internal object VideoEncoderProbe {
    private const val TAG = "OpenMirrorVideoProbe"

    fun probe(): List<VideoEncoderProfile> {
        val raw = mutableListOf<RawVideoEncoder>()
        try {
            val codecs = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            for (info in codecs) {
                if (!info.isEncoder) continue
                val hardware = isHardware(info)
                for ((codec, mime) in listOf(
                    VIDEO_CODEC_H264 to MIME_VIDEO_H264,
                    VIDEO_CODEC_H265 to MIME_VIDEO_H265,
                )) {
                    if (codec == VIDEO_CODEC_H265 && !hardware) continue
                    if (!info.supportedTypes.contains(mime)) continue
                    val capabilities = try {
                        info.getCapabilitiesForType(mime)
                    } catch (_: Exception) {
                        continue
                    }
                    if (!capabilities.colorFormats.contains(
                            MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface
                        )
                    ) {
                        continue
                    }
                    val video = capabilities.videoCapabilities ?: continue
                    val widths = video.supportedWidths
                    val heights = video.supportedHeights
                    val frameRates = video.supportedFrameRates
                    val bitrates = video.bitrateRange
                    val minKbps = maxOf(
                        ABR_MIN_BITRATE_KBPS.toLong(),
                        (bitrates.lower.toLong() + 999) / 1000,
                    ).toInt()
                    val maxKbps = minOf(
                        ABR_MAX_BITRATE_KBPS.toLong(),
                        bitrates.upper.toLong() / 1000,
                    ).toInt()
                    raw += RawVideoEncoder(
                        codec = codec,
                        mimeType = mime,
                        name = info.name,
                        hardware = hardware,
                        maxWidth = widths.upper,
                        maxHeight = heights.upper,
                        maxFps = frameRates.upper,
                        minBitrateKbps = minKbps,
                        maxBitrateKbps = maxKbps,
                        widthAlignment = video.widthAlignment,
                        heightAlignment = video.heightAlignment,
                    )
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "video encoder probe failed: ${e.javaClass.simpleName}: ${e.message}")
        }
        return selectVideoEncoderProfiles(raw)
    }

    private fun isHardware(info: MediaCodecInfo): Boolean =
        if (Build.VERSION.SDK_INT >= 29) {
            info.isHardwareAccelerated
        } else {
            !info.name.startsWith("OMX.google.") && !info.name.startsWith("c2.android.")
        }
}
