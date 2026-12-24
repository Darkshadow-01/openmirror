package com.openmirror.server

/**
 * Pure-JVM video encoder capability/quality planning for #100.
 *
 * Android MediaCodec probing lives in [VideoEncoderProbe]; everything here is
 * deterministic and fail-closed so unit tests cover fallback, scaling and
 * live-apply bounds without framework mocks.
 */

internal const val MIME_VIDEO_H264: String = "video/avc"
internal const val MIME_VIDEO_H265: String = "video/hevc"

internal data class RawVideoEncoder(
    val codec: Int,
    val mimeType: String,
    val name: String,
    val hardware: Boolean,
    val maxWidth: Int,
    val maxHeight: Int,
    val maxFps: Int,
    val minBitrateKbps: Int,
    val maxBitrateKbps: Int,
    val widthAlignment: Int = 2,
    val heightAlignment: Int = 2,
)

internal data class VideoEncoderProfile(
    val codec: Int,
    val mimeType: String,
    val name: String,
    val hardware: Boolean,
    val maxWidth: Int,
    val maxHeight: Int,
    val maxFps: Int,
    val minBitrateKbps: Int,
    val maxBitrateKbps: Int,
    val widthAlignment: Int = 2,
    val heightAlignment: Int = 2,
) {
    fun toProtocolSupport(): VideoCodecSupport = VideoCodecSupport(
        codec = codec,
        maxWidth = maxWidth,
        maxHeight = maxHeight,
        maxFps = maxFps,
        minBitrateKbps = minBitrateKbps,
        maxBitrateKbps = maxBitrateKbps,
    )
}

internal data class VideoEncodingPlan(
    val codec: Int,
    val width: Int,
    val height: Int,
    val frameRate: Int,
    val bitrateKbps: Int,
)

internal fun videoMimeType(codec: Int): String? = when (codec) {
    VIDEO_CODEC_H264 -> MIME_VIDEO_H264
    VIDEO_CODEC_H265 -> MIME_VIDEO_H265
    else -> null
}

/** Clamp one probed encoder to the append-only protocol bounds and validate. */
internal fun rawVideoEncoderProfile(raw: RawVideoEncoder): VideoEncoderProfile? {
    if (!validVideoCodec(raw.codec)) return null
    if (raw.maxWidth <= 0 || raw.maxHeight <= 0 || raw.maxFps <= 0) return null
    val maxWidth = raw.maxWidth.coerceAtMost(VIDEO_MAX_DIMENSION)
    val maxHeight = raw.maxHeight.coerceAtMost(VIDEO_MAX_DIMENSION)
    val maxFps = raw.maxFps.coerceAtMost(VIDEO_MAX_FPS)
    val minBitrate = maxOf(raw.minBitrateKbps, ABR_MIN_BITRATE_KBPS)
    val maxBitrate = minOf(raw.maxBitrateKbps, ABR_MAX_BITRATE_KBPS)
    if (minBitrate > maxBitrate) return null
    val profile = VideoEncoderProfile(
        codec = raw.codec,
        mimeType = raw.mimeType.ifBlank { videoMimeType(raw.codec) ?: return null },
        name = raw.name,
        hardware = raw.hardware,
        maxWidth = maxWidth,
        maxHeight = maxHeight,
        maxFps = maxFps,
        minBitrateKbps = minBitrate,
        maxBitrateKbps = maxBitrate,
        widthAlignment = raw.widthAlignment.coerceAtLeast(1),
        heightAlignment = raw.heightAlignment.coerceAtLeast(1),
    )
    return profile.takeIf {
        validVideoCapabilities(VideoCapabilities(listOf(it.toProtocolSupport())))
    }
}

/**
 * Pick at most one encoder per codec: hardware H.265 only, hardware H.264
 * preferred with software H.264 as fallback when no hardware H.264 exists.
 */
internal fun selectVideoEncoderProfiles(raw: List<RawVideoEncoder>): List<VideoEncoderProfile> {
    val selected = mutableListOf<VideoEncoderProfile>()
    for (codec in listOf(VIDEO_CODEC_H264, VIDEO_CODEC_H265)) {
        val candidates = raw
            .filter { it.codec == codec && (codec == VIDEO_CODEC_H264 || it.hardware) }
            .mapNotNull { rawVideoEncoderProfile(it) }
        val preferred = if (codec == VIDEO_CODEC_H264) {
            candidates.filter { it.hardware }.ifEmpty { candidates }
        } else {
            candidates
        }
        val best = preferred.maxWithOrNull(
            compareBy<VideoEncoderProfile>(
                { it.maxWidth.toLong() * it.maxHeight.toLong() },
                { it.maxFps },
                { it.maxBitrateKbps },
            )
        ) ?: continue
        selected += best
    }
    return selected
}

internal fun scaleVideoDimensions(
    sourceWidth: Int,
    sourceHeight: Int,
    maxSize: Int,
    maxWidth: Int,
    maxHeight: Int,
    widthAlignment: Int = 2,
    heightAlignment: Int = 2,
): Pair<Int, Int>? {
    if (sourceWidth <= 0 || sourceHeight <= 0 || maxWidth <= 0 || maxHeight <= 0) return null
    if (maxSize < 0) return null
    var width = sourceWidth.toLong()
    var height = sourceHeight.toLong()
    if (maxSize > 0 && maxOf(width, height) > maxSize) {
        if (width >= height) {
            height = height * maxSize / width
            width = maxSize.toLong()
        } else {
            width = width * maxSize / height
            height = maxSize.toLong()
        }
    }
    if (width > maxWidth || height > maxHeight) {
        if (width * maxHeight > height * maxWidth) {
            height = height * maxWidth / width
            width = maxWidth.toLong()
        } else {
            width = width * maxHeight / height
            height = maxHeight.toLong()
        }
    }
    val alignW = widthAlignment.coerceAtLeast(1).toLong()
    val alignH = heightAlignment.coerceAtLeast(1).toLong()
    width = (width / alignW) * alignW
    height = (height / alignH) * alignH
    if (width <= 0 || height <= 0 || width > maxWidth || height > maxHeight) return null
    return width.toInt() to height.toInt()
}

/** Validate desktop settings against reported hardware bounds; no silent clamping. */
internal fun planVideoSettings(
    sourceWidth: Int,
    sourceHeight: Int,
    settings: VideoSettings,
    profiles: List<VideoEncoderProfile>,
): VideoEncodingPlan? {
    if (!validVideoSettings(settings)) return null
    val profile = profiles.firstOrNull { it.codec == settings.codec } ?: return null
    if (settings.maxFps > profile.maxFps) return null
    if (settings.bitrateKbps !in profile.minBitrateKbps..profile.maxBitrateKbps) return null
    val size = scaleVideoDimensions(
        sourceWidth = sourceWidth,
        sourceHeight = sourceHeight,
        maxSize = settings.maxSize,
        maxWidth = profile.maxWidth,
        maxHeight = profile.maxHeight,
        widthAlignment = profile.widthAlignment,
        heightAlignment = profile.heightAlignment,
    ) ?: return null
    return VideoEncodingPlan(
        codec = settings.codec,
        width = size.first,
        height = size.second,
        frameRate = settings.maxFps,
        bitrateKbps = settings.bitrateKbps,
    )
}

/**
 * Best-effort opposite-codec plan when a hardware codec fails to start/restart:
 * clamp FPS/bitrate to the fallback profile and scale to its dimensions.
 */
internal fun fallbackVideoPlan(
    sourceWidth: Int,
    sourceHeight: Int,
    settings: VideoSettings,
    codec: Int,
    profiles: List<VideoEncoderProfile>,
): VideoEncodingPlan? {
    val profile = profiles.firstOrNull { it.codec == codec } ?: return null
    val clamped = settings.copy(
        codec = codec,
        maxFps = settings.maxFps.coerceIn(1, profile.maxFps),
        bitrateKbps = settings.bitrateKbps.coerceIn(profile.minBitrateKbps, profile.maxBitrateKbps),
    )
    return planVideoSettings(sourceWidth, sourceHeight, clamped, profiles)
}

/** Startup plan for the machine's preferred codec, clamped to probe bounds. */
internal fun initialVideoPlan(
    sourceWidth: Int,
    sourceHeight: Int,
    codec: Int,
    frameRate: Int,
    bitrateKbps: Int,
    profiles: List<VideoEncoderProfile>,
): VideoEncodingPlan? {
    if (!validVideoCodec(codec) || frameRate <= 0 || bitrateKbps <= 0) return null
    val profile = profiles.firstOrNull { it.codec == codec } ?: return null
    val size = scaleVideoDimensions(
        sourceWidth = sourceWidth,
        sourceHeight = sourceHeight,
        maxSize = 0,
        maxWidth = profile.maxWidth,
        maxHeight = profile.maxHeight,
        widthAlignment = profile.widthAlignment,
        heightAlignment = profile.heightAlignment,
    ) ?: return null
    return VideoEncodingPlan(
        codec = codec,
        width = size.first,
        height = size.second,
        frameRate = frameRate.coerceAtMost(profile.maxFps).coerceIn(1, VIDEO_MAX_FPS),
        bitrateKbps = bitrateKbps.coerceIn(profile.minBitrateKbps, profile.maxBitrateKbps),
    )
}
