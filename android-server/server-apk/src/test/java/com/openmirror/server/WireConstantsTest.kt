package com.openmirror.server

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Rust↔Kotlin wire constants are checked as data: `wire-constants.json` is
 * generated from the Rust consts by `crates/core/tests/gen_vectors.rs`, and
 * this test fails naming the exact constant that drifted.
 */
class WireConstantsTest {

    @Test
    fun kotlinMirrorMatchesGeneratedRustWireConstants() {
        val stream = javaClass.classLoader!!.getResourceAsStream("wire-constants.json")
            ?: throw RuntimeException("wire-constants.json not found")
        val json = JSONObject(String(stream.readBytes()))

        val expected = linkedMapOf(
            "SESSION_INFO_FRAME_TYPE" to SESSION_INFO_FRAME_TYPE.toLong(),
            "SESSION_INFO_MAX_BYTES" to SESSION_INFO_MAX_BYTES.toLong(),
            "CLIPBOARD_TEXT_MAX_BYTES" to CLIPBOARD_TEXT_MAX_BYTES.toLong(),
            "TEXT_INPUT_MAX_BYTES" to TEXT_INPUT_MAX_BYTES.toLong(),
            "MULTI_TOUCH_VARIANT" to MULTI_TOUCH_VARIANT.toLong(),
            "DEVICE_CONTROL_VARIANT" to DEVICE_CONTROL_VARIANT.toLong(),
            "INPUT_MODE_VARIANT" to INPUT_MODE_VARIANT.toLong(),
            "RELATIVE_MOUSE_VARIANT" to RELATIVE_MOUSE_VARIANT.toLong(),
            "MULTI_TOUCH_MAX_POINTERS" to MULTI_TOUCH_MAX_POINTERS.toLong(),
            "MULTI_TOUCH_MAX_POINTER_ID" to MULTI_TOUCH_MAX_POINTER_ID.toLong(),
            "FRAME_TYPE_AUDIO" to FRAME_TYPE_AUDIO.toLong(),
            "FRAME_TYPE_NOTIFICATION" to FRAME_TYPE_NOTIFICATION.toLong(),
            "FRAME_TYPE_NOTIFICATION_REPLY" to FRAME_TYPE_NOTIFICATION_REPLY.toLong(),
            "FRAME_TYPE_FILE_TRANSFER_HEADER" to FRAME_TYPE_FILE_TRANSFER_HEADER.toLong(),
            "FRAME_TYPE_FILE_CHUNK" to FRAME_TYPE_FILE_CHUNK.toLong(),
            "FRAME_TYPE_FILE_RESUME" to FRAME_TYPE_FILE_RESUME.toLong(),
            "FRAME_TYPE_FILE_HASH" to FRAME_TYPE_FILE_HASH.toLong(),
            "FRAME_TYPE_CAPABILITY_NEGOTIATION" to FRAME_TYPE_CAPABILITY_NEGOTIATION.toLong(),
            "FRAME_TYPE_HEARTBEAT" to FRAME_TYPE_HEARTBEAT.toLong(),
            "FRAME_TYPE_ABR_FEEDBACK" to FRAME_TYPE_ABR_FEEDBACK.toLong(),
            "FRAME_TYPE_HANDOFF_ACK" to LAN_FRAME_TYPE_HANDOFF_ACK.toLong(),
            "FRAME_TYPE_PAIRING_PROOF" to FRAME_TYPE_PAIRING_PROOF.toLong(),
            "FRAME_TYPE_PAIRING_ACK" to FRAME_TYPE_PAIRING_ACK.toLong(),
            "FRAME_TYPE_VIDEO_CAPABILITIES" to FRAME_TYPE_VIDEO_CAPABILITIES.toLong(),
            "FRAME_TYPE_VIDEO_SETTINGS" to FRAME_TYPE_VIDEO_SETTINGS.toLong(),
            "VIDEO_CODEC_H264" to VIDEO_CODEC_H264.toLong(),
            "VIDEO_CODEC_H265" to VIDEO_CODEC_H265.toLong(),
            "VIDEO_CAPABILITIES_MAX_CODECS" to VIDEO_CAPABILITIES_MAX_CODECS.toLong(),
            "VIDEO_MAX_DIMENSION" to VIDEO_MAX_DIMENSION.toLong(),
            "VIDEO_MIN_MAX_SIZE" to VIDEO_MIN_MAX_SIZE.toLong(),
            "VIDEO_MAX_FPS" to VIDEO_MAX_FPS.toLong(),
            "HANDOFF_ACK_VERSION" to HANDOFF_ACK_VERSION.toLong(),
            "HANDOFF_ACK_BYTES" to HANDOFF_ACK_LEN.toLong(),
            "AUDIO_OPUS_SAMPLE_RATE_HZ" to AUDIO_OPUS_SAMPLE_RATE_HZ.toLong(),
            "AUDIO_OPUS_FRAME_DURATION_MS" to AUDIO_OPUS_FRAME_DURATION_MS.toLong(),
            "AUDIO_OPUS_MAX_BYTES" to AUDIO_OPUS_MAX_BYTES.toLong(),
            "AUDIO_MAX_CHANNELS" to AUDIO_MAX_CHANNELS.toLong(),
            "NOTIFICATION_APP_NAME_MAX_BYTES" to NOTIFICATION_APP_NAME_MAX_BYTES.toLong(),
            "NOTIFICATION_TITLE_MAX_BYTES" to NOTIFICATION_TITLE_MAX_BYTES.toLong(),
            "NOTIFICATION_BODY_MAX_BYTES" to NOTIFICATION_BODY_MAX_BYTES.toLong(),
            "NOTIFICATION_ICON_MAX_BYTES" to NOTIFICATION_ICON_MAX_BYTES.toLong(),
            "QUICK_REPLY_TEXT_MAX_BYTES" to QUICK_REPLY_TEXT_MAX_BYTES.toLong(),
            "FILE_CHUNK_DEFAULT_BYTES" to FILE_CHUNK_DEFAULT_BYTES.toLong(),
            "FILE_CHUNK_MAX_BYTES" to FILE_CHUNK_MAX_BYTES.toLong(),
            "FILE_NAME_MAX_BYTES" to FILE_NAME_MAX_BYTES.toLong(),
            "FILE_SHA256_LEN" to FILE_SHA256_LEN.toLong(),
            "FILE_TRANSFER_MAX_BYTES" to FILE_TRANSFER_MAX_BYTES,
            "PROTOCOL_VERSION" to PROTOCOL_VERSION.toLong(),
            "MIN_SUPPORTED_PROTOCOL_VERSION" to MIN_SUPPORTED_PROTOCOL_VERSION.toLong(),
            "CAPABILITY_VIDEO" to CAPABILITY_VIDEO.toLong(),
            "CAPABILITY_AUDIO" to CAPABILITY_AUDIO.toLong(),
            "CAPABILITY_CONTROL" to CAPABILITY_CONTROL.toLong(),
            "CAPABILITY_CLIPBOARD" to CAPABILITY_CLIPBOARD.toLong(),
            "CAPABILITY_NOTIFICATIONS" to CAPABILITY_NOTIFICATIONS.toLong(),
            "CAPABILITY_FILE_TRANSFER" to CAPABILITY_FILE_TRANSFER.toLong(),
            "KNOWN_CAPABILITIES" to KNOWN_CAPABILITIES.toLong(),
            "CAPABILITY_DISPLAY_NAME_MAX_BYTES" to CAPABILITY_DISPLAY_NAME_MAX_BYTES.toLong(),
            "ABR_START_KBPS" to ABR_START_KBPS.toLong(),
            "ABR_MIN_BITRATE_KBPS" to ABR_MIN_BITRATE_KBPS.toLong(),
            "ABR_MAX_BITRATE_KBPS" to ABR_MAX_BITRATE_KBPS.toLong(),
            "ABR_MAX_RTT_US" to ABR_MAX_RTT_US.toLong(),
            "ABR_MAX_DECODE_P50_US" to ABR_MAX_DECODE_P50_US.toLong(),
            "INJECTOR_TOKEN_BYTES" to INJECTOR_TOKEN_LEN.toLong(),
            "QR_PAIRING_URI_VERSION" to QR_PAIRING_URI_VERSION.toLong(),
            "QR_PAIRING_SECRET_BYTES" to QR_PAIRING_SECRET_BYTES.toLong(),
            "QR_PAIRING_PROOF_VERSION" to QR_PAIRING_PROOF_VERSION.toLong(),
            "QR_PAIRING_PROOF_BYTES" to QR_PAIRING_PROOF_BYTES.toLong(),
            "QR_PAIRING_ACK_BYTES" to QR_PAIRING_ACK_BYTES.toLong(),
            "QR_PAIRING_DEFAULT_TTL_MS" to QR_PAIRING_DEFAULT_TTL_MS,
            "QR_PAIRING_MAX_TTL_MS" to QR_PAIRING_MAX_TTL_MS,
            "QR_PAIRING_MAX_FAILED_ATTEMPTS" to QR_PAIRING_MAX_FAILED_ATTEMPTS.toLong(),
        )

        assertEquals(
            "wire-constants.json keys drifted from WireConstantsTest coverage",
            expected.keys,
            json.keys().asSequence().toSet(),
        )
        for ((name, actual) in expected) {
            assertEquals(
                "Kotlin constant $name drifted from Rust wire-constants.json",
                json.getLong(name),
                actual,
            )
        }
    }
}
