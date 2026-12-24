package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** #100: pure-JVM codec probe selection, scaling, bounds and encoder planning. */
class VideoEncodingTest {

    private fun raw(
        codec: Int,
        name: String,
        hardware: Boolean,
        maxWidth: Int,
        maxHeight: Int,
        maxFps: Int = 60,
        minBitrateKbps: Int = 1_000,
        maxBitrateKbps: Int = 25_000,
    ) = RawVideoEncoder(
        codec = codec,
        mimeType = "",
        name = name,
        hardware = hardware,
        maxWidth = maxWidth,
        maxHeight = maxHeight,
        maxFps = maxFps,
        minBitrateKbps = minBitrateKbps,
        maxBitrateKbps = maxBitrateKbps,
    )

    private fun profile(
        codec: Int,
        name: String,
        hardware: Boolean,
        maxWidth: Int,
        maxHeight: Int,
        maxFps: Int = 60,
        minBitrateKbps: Int = 1_000,
        maxBitrateKbps: Int = 25_000,
    ): VideoEncoderProfile = rawVideoEncoderProfile(
        raw(codec, name, hardware, maxWidth, maxHeight, maxFps, minBitrateKbps, maxBitrateKbps)
    )!!

    @Test
    fun hardwareH265OnlyAndHardwareH264PreferredWithSoftwareFallback() {
        val selected = selectVideoEncoderProfiles(
            listOf(
                raw(VIDEO_CODEC_H264, "sw-h264-big", false, 4096, 4096, 120),
                raw(VIDEO_CODEC_H264, "hw-h264", true, 1920, 1080, 60),
                raw(VIDEO_CODEC_H265, "sw-h265", false, 8192, 8192, 120),
                raw(VIDEO_CODEC_H265, "hw-h265", true, 3840, 2160, 60),
            )
        )
        assertEquals(listOf(VIDEO_CODEC_H264, VIDEO_CODEC_H265), selected.map { it.codec })
        assertEquals("hw-h264", selected[0].name)
        assertEquals("hw-h265", selected[1].name)

        // No hardware H.265: omitted; software H.264 remains the honest fallback.
        val fallback = selectVideoEncoderProfiles(
            listOf(
                raw(VIDEO_CODEC_H264, "sw-h264", false, 1920, 1080, 60),
                raw(VIDEO_CODEC_H265, "sw-h265", false, 8192, 8192, 120),
            )
        )
        assertEquals(listOf(VIDEO_CODEC_H264), fallback.map { it.codec })
        assertEquals("sw-h264", fallback[0].name)
        assertFalse(fallback[0].hardware)
    }

    @Test
    fun probeRangesClampToProtocolBoundsAndRejectInvalidEncoders() {
        val clamped = rawVideoEncoderProfile(
            raw(VIDEO_CODEC_H265, "hw-h265", true, 10_000, 9_000, 240, 500, 30_000)
        )
        assertNotNull(clamped)
        assertEquals(VIDEO_MAX_DIMENSION, clamped!!.maxWidth)
        assertEquals(VIDEO_MAX_DIMENSION, clamped.maxHeight)
        assertEquals(VIDEO_MAX_FPS, clamped.maxFps)
        assertEquals(ABR_MIN_BITRATE_KBPS, clamped.minBitrateKbps)
        assertEquals(ABR_MAX_BITRATE_KBPS, clamped.maxBitrateKbps)

        assertNull(rawVideoEncoderProfile(raw(2, "bad-codec", true, 1920, 1080)))
        assertNull(rawVideoEncoderProfile(raw(VIDEO_CODEC_H264, "zero-width", false, 0, 1080)))
        assertNull(rawVideoEncoderProfile(raw(VIDEO_CODEC_H264, "zero-fps", false, 1920, 1080, 0)))
        assertNull(
            rawVideoEncoderProfile(
                raw(VIDEO_CODEC_H264, "bad-bitrate", false, 1920, 1080, 60, 20_000, 10_000)
            )
        )
        assertNull(
            rawVideoEncoderProfile(
                raw(VIDEO_CODEC_H264, "above-protocol", false, 1920, 1080, 60, 30_000, 30_000)
            )
        )
    }

    @Test
    fun scalingFitsMaxSizeHardwareBoundsAndAlignment() {
        assertEquals(
            1920 to 1080,
            scaleVideoDimensions(1920, 1080, 0, VIDEO_MAX_DIMENSION, VIDEO_MAX_DIMENSION),
        )
        assertEquals(1280 to 720, scaleVideoDimensions(1920, 1080, 1280, 8192, 8192))
        assertEquals(1280 to 720, scaleVideoDimensions(1920, 1080, 0, 1280, 720))
        assertEquals(1000 to 562, scaleVideoDimensions(1920, 1080, 1001, 8192, 8192))
        assertEquals(576 to 1280, scaleVideoDimensions(1080, 2400, 1280, 8192, 8192))

        assertNull(scaleVideoDimensions(0, 1080, 1280, 8192, 8192))
        assertNull(scaleVideoDimensions(1920, 1080, -1, 8192, 8192))
        assertNull(scaleVideoDimensions(1920, 1080, 1, 8192, 8192))
        assertNull(scaleVideoDimensions(1920, 1080, 0, 0, 1080))
    }

    @Test
    fun settingsPlanValidatesProbedCodecFpsBitrateAndScalesResolution() {
        val profiles = listOf(
            profile(VIDEO_CODEC_H264, "hw-h264", true, 1920, 1080, 60, 1_000, 10_000)
        )
        val base = VideoSettings(
            codec = VIDEO_CODEC_H264,
            maxSize = 1280,
            maxFps = 60,
            bitrateKbps = 8_000,
        )
        assertEquals(
            VideoEncodingPlan(VIDEO_CODEC_H264, 1280, 720, 60, 8_000),
            planVideoSettings(1920, 1080, base, profiles),
        )
        assertEquals(
            VideoEncodingPlan(VIDEO_CODEC_H264, 1920, 1080, 60, 8_000),
            planVideoSettings(1920, 1080, base.copy(maxSize = 0), profiles),
        )

        assertNull(planVideoSettings(1920, 1080, base.copy(codec = VIDEO_CODEC_H265), profiles))
        assertNull(planVideoSettings(1920, 1080, base.copy(maxFps = 61), profiles))
        assertNull(planVideoSettings(1920, 1080, base.copy(bitrateKbps = 999), profiles))
        assertNull(planVideoSettings(1920, 1080, base.copy(bitrateKbps = 10_001), profiles))
        assertNull(planVideoSettings(1920, 1080, base.copy(maxSize = 63), profiles))
    }

    @Test
    fun hardwareFallbackClampsToH264Bounds() {
        val profiles = listOf(
            profile(VIDEO_CODEC_H264, "sw-h264", false, 1920, 1080, 30, 1_000, 8_000),
            profile(VIDEO_CODEC_H265, "hw-h265", true, 3840, 2160, 60, 2_000, 16_000),
        )
        assertEquals(
            VideoEncodingPlan(VIDEO_CODEC_H264, 1280, 720, 30, 8_000),
            fallbackVideoPlan(
                3840, 2160,
                VideoSettings(VIDEO_CODEC_H265, 1280, 60, 16_000),
                VIDEO_CODEC_H264,
                profiles,
            ),
        )
        assertNull(
            fallbackVideoPlan(
                3840, 2160,
                VideoSettings(VIDEO_CODEC_H264, 1280, 60, 8_000),
                VIDEO_CODEC_H265,
                listOf(profiles[0]),
            )
        )
    }

    @Test
    fun initialPlanUsesProfileBoundsAndRejectsMissingCodec() {
        val profiles = listOf(
            profile(VIDEO_CODEC_H264, "hw-h264", true, 1920, 1080),
            profile(VIDEO_CODEC_H265, "hw-h265", true, 2560, 1440, 30, 2_000, 8_000),
        )
        assertEquals(
            VideoEncodingPlan(VIDEO_CODEC_H265, 2560, 1440, 30, 8_000),
            initialVideoPlan(3840, 2160, VIDEO_CODEC_H265, 120, 30_000, profiles),
        )
        assertNull(initialVideoPlan(1920, 1080, 2, 60, 8_000, profiles))
        assertNull(
            initialVideoPlan(
                1920, 1080, VIDEO_CODEC_H265, 60, 8_000,
                listOf(profile(VIDEO_CODEC_H264, "hw-h264", true, 1920, 1080)),
            )
        )
        assertNull(initialVideoPlan(1920, 1080, VIDEO_CODEC_H264, 0, 8_000, profiles))
        assertNull(initialVideoPlan(1920, 1080, VIDEO_CODEC_H264, 60, 0, profiles))
    }

    @Test
    fun encoderSettingsApplyHonestlyWithinProbedBounds() {
        val h264 = profile(VIDEO_CODEC_H264, "hw-h264", true, 1920, 1080, 60, 1_000, 10_000)
        val h265 = profile(VIDEO_CODEC_H265, "hw-h265", true, 2560, 1440, 60, 2_000, 12_000)
        val encoder = H264Encoder(1920, 1080, profiles = listOf(h264, h265))
        assertEquals(VIDEO_CODEC_H264, encoder.codec)

        assertTrue(
            encoder.applyVideoSettings(
                VideoSettings(VIDEO_CODEC_H265, 1280, 60, 12_000)
            )
        )
        assertEquals(VIDEO_CODEC_H265, encoder.codec)
        assertEquals(1280, encoder.width)
        assertEquals(720, encoder.height)
        assertEquals(60, encoder.frameRate)
        assertEquals(12_000, encoder.bitrateKbps)

        // Unsupported codec/fps/bitrate (outside probed range) is rejected and
        // leaves the previous encoder plan untouched.
        assertFalse(
            encoder.applyVideoSettings(
                VideoSettings(VIDEO_CODEC_H265, 1280, 60, 12_001)
            )
        )
        assertEquals(VIDEO_CODEC_H265, encoder.codec)
        assertFalse(
            encoder.applyVideoSettings(
                VideoSettings(VIDEO_CODEC_H265, 1280, 61, 8_000)
            )
        )
        assertFalse(
            encoder.applyVideoSettings(
                VideoSettings(VIDEO_CODEC_H265, 1280, 60, 1_500)
            )
        )
        assertEquals(12_000, encoder.bitrateKbps)

        assertTrue(
            encoder.applyVideoSettings(
                VideoSettings(VIDEO_CODEC_H264, 0, 30, 4_000)
            )
        )
        assertEquals(VIDEO_CODEC_H264, encoder.codec)
        assertEquals(1920, encoder.width)
        assertEquals(1080, encoder.height)
        assertEquals(30, encoder.frameRate)
        assertEquals(4_000, encoder.bitrateKbps)

        assertEquals(1_000, encoder.updateBitrateKbps(0))
        assertEquals(10_000, encoder.updateBitrateKbps(20_000))
        assertEquals(5_000, encoder.updateBitrateKbps(5_000))

        val h264Only = H264Encoder(1920, 1080, profiles = listOf(h264))
        assertFalse(
            h264Only.applyVideoSettings(
                VideoSettings(VIDEO_CODEC_H265, 1280, 60, 8_000)
            )
        )
        assertEquals(VIDEO_CODEC_H264, h264Only.codec)

        // Malformed/out-of-range settings fail closed and leave the plan untouched.
        assertFalse(encoder.applyVideoSettings(VideoSettings(2, 0, 60, 8_000)))
        assertFalse(encoder.applyVideoSettings(VideoSettings(VIDEO_CODEC_H264, 63, 60, 8_000)))
        assertFalse(encoder.applyVideoSettings(VideoSettings(VIDEO_CODEC_H264, 0, 0, 8_000)))
        assertFalse(encoder.applyVideoSettings(VideoSettings(VIDEO_CODEC_H264, 0, 121, 8_000)))
        assertFalse(encoder.applyVideoSettings(VideoSettings(VIDEO_CODEC_H264, 0, 60, 25_001)))
        assertEquals(VIDEO_CODEC_H264, encoder.codec)
        assertEquals(30, encoder.frameRate)
        assertEquals(5_000, encoder.bitrateKbps)
    }
}
