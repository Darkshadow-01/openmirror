package com.openmirror.server

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** #100: Kotlin video capability/settings codecs must match the Rust vectors byte-exact. */
class VideoCapabilitiesWireTest {
    private val vectors: JSONObject by lazy {
        val stream = javaClass.classLoader!!.getResourceAsStream("crypto-vectors.json")
            ?: throw RuntimeException("crypto-vectors.json not found")
        JSONObject(String(stream.readBytes()))
    }

    private fun support(codec: Int, width: Int = 1920, height: Int = 1080, fps: Int = 60) =
        VideoCodecSupport(
            codec = codec,
            maxWidth = width,
            maxHeight = height,
            maxFps = fps,
            minBitrateKbps = 1_000,
            maxBitrateKbps = 25_000,
        )

    private fun hex(data: ByteArray): String = data.joinToString("") { "%02x".format(it) }

    @Test
    fun goldenVectorsMatchRust() {
        val caps = VideoCapabilities(
            listOf(support(VIDEO_CODEC_H264), support(VIDEO_CODEC_H265, 3840, 2160))
        )
        val encoded = encodeVideoCapabilities(caps)
        assertNotNull(encoded)
        assertEquals(vectors.getString("video_capabilities_hex"), hex(encoded!!))
        assertEquals(caps, decodeVideoCapabilities(encoded))

        val settings = VideoSettings(
            codec = VIDEO_CODEC_H265,
            maxSize = 1920,
            maxFps = 60,
            bitrateKbps = 12_000,
        )
        val encodedSettings = encodeVideoSettings(settings)
        assertNotNull(encodedSettings)
        assertEquals(vectors.getString("video_settings_hex"), hex(encodedSettings!!))
        assertEquals(settings, decodeVideoSettings(encodedSettings))
    }

    @Test
    fun emptyAndNativeSettingsAreValid() {
        assertEquals(VideoCapabilities(emptyList()), decodeVideoCapabilities(encodeVideoCapabilities(VideoCapabilities(emptyList()))!!))
        val native = VideoSettings(VIDEO_CODEC_H264, 0, 120, 1_000)
        assertEquals(native, decodeVideoSettings(encodeVideoSettings(native)!!))
    }

    @Test
    fun malformedCapabilitiesFailClosed() {
        val valid = encodeVideoCapabilities(VideoCapabilities(listOf(support(VIDEO_CODEC_H264))))!!
        assertNull(decodeVideoCapabilities(valid + byteArrayOf(0)))
        assertNull(decodeVideoCapabilities(valid.copyOf(valid.size - 1)))

        // Hostile count is rejected before allocation.
        assertNull(decodeVideoCapabilities(ByteArray(8) { 0xFF.toByte() }))
        assertNull(decodeVideoCapabilities(ByteArray(0)))

        listOf(
            support(2),
            support(81, 9000),
            support(VIDEO_CODEC_H264, height = 0),
            support(VIDEO_CODEC_H264, height = VIDEO_MAX_DIMENSION + 1),
            support(VIDEO_CODEC_H264, fps = 0),
            support(VIDEO_CODEC_H264, fps = VIDEO_MAX_FPS + 1),
            support(VIDEO_CODEC_H264).copy(minBitrateKbps = 999),
            support(VIDEO_CODEC_H264).copy(maxBitrateKbps = 25_001),
            support(VIDEO_CODEC_H264).copy(minBitrateKbps = 20_000, maxBitrateKbps = 1_000),
        ).forEach { assertNull(encodeVideoCapabilities(VideoCapabilities(listOf(it)))) }

        assertNull(encodeVideoCapabilities(VideoCapabilities(listOf(support(0), support(0)))))
        assertNull(encodeVideoCapabilities(VideoCapabilities(listOf(support(0), support(1), support(0)))))

        // Duplicate codec on the wire is rejected after decode.
        val duplicateBytes = ByteArray(8 + 38)
        ByteBufferLe.putU64(duplicateBytes, 0, 2)
        System.arraycopy(valid, 8, duplicateBytes, 8, 19)
        System.arraycopy(valid, 8, duplicateBytes, 27, 19)
        assertNull(decodeVideoCapabilities(duplicateBytes))
    }

    @Test
    fun settingsMustFitAdvertisedEncoderSupport() {
        val caps = VideoCapabilities(
            listOf(
                support(VIDEO_CODEC_H264).copy(maxFps = 30, maxBitrateKbps = 8_000)
            )
        )
        val ok = VideoSettings(VIDEO_CODEC_H264, 0, 30, 8_000)
        assertTrue(videoCapabilitiesSupportSettings(caps, ok))
        assertTrue(
            videoCapabilitiesSupportSettings(
                caps,
                VideoSettings(VIDEO_CODEC_H264, 1920, 30, 1_000),
            )
        )
        for (bad in listOf(
            VideoSettings(VIDEO_CODEC_H265, 0, 30, 8_000),
            VideoSettings(VIDEO_CODEC_H264, 0, 31, 8_000),
            VideoSettings(VIDEO_CODEC_H264, 0, 30, 999),
            VideoSettings(VIDEO_CODEC_H264, 0, 30, 8_001),
            VideoSettings(VIDEO_CODEC_H264, 1921, 30, 8_000),
            VideoSettings(2, 0, 30, 8_000),
        )) {
            assertFalse(videoCapabilitiesSupportSettings(caps, bad))
        }
        assertFalse(
            videoCapabilitiesSupportSettings(
                VideoCapabilities(emptyList()),
                VideoSettings(VIDEO_CODEC_H264, 0, 30, 8_000),
            )
        )
    }

    @Test
    fun malformedSettingsFailClosed() {
        val valid = encodeVideoSettings(VideoSettings(VIDEO_CODEC_H264, 1920, 60, 12_000))!!
        assertNull(decodeVideoSettings(valid + byteArrayOf(0)))
        assertNull(decodeVideoSettings(valid.copyOf(valid.size - 1)))
        assertNull(decodeVideoSettings(ByteArray(10)))
        listOf(
            VideoSettings(2, 1920, 60, 12_000),
            VideoSettings(VIDEO_CODEC_H264, 1, 60, 12_000),
            VideoSettings(VIDEO_CODEC_H264, 63, 60, 12_000),
            VideoSettings(VIDEO_CODEC_H264, VIDEO_MAX_DIMENSION + 1, 60, 12_000),
            VideoSettings(VIDEO_CODEC_H264, 1920, 0, 12_000),
            VideoSettings(VIDEO_CODEC_H264, 1920, VIDEO_MAX_FPS + 1, 12_000),
            VideoSettings(VIDEO_CODEC_H264, 1920, 60, 999),
            VideoSettings(VIDEO_CODEC_H264, 1920, 60, 25_001),
        ).forEach { assertNull(encodeVideoSettings(it)) }
    }
}

private object ByteBufferLe {
    fun putU64(dst: ByteArray, offset: Int, value: Long) {
        for (i in 0 until 8) dst[offset + i] = (value shr (8 * i)).toByte()
    }
}
