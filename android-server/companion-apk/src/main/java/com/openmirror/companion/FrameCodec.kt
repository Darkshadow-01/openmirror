package com.openmirror.companion

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Frame codec helpers for the OpenMirror wire protocol.
 *
 * G0 wire note: the LIVE video send path (MirrorQuicServer.buildEncryptedVideoFrame)
 * writes true Rust bincode — [BINCODE_FRAME_TYPE_VIDEO] / [BINCODE_PAYLOAD_VIDEO]
 * plus a u64 Vec length. The [encodeVideoFrame] / [encodeHeartbeat] / [decodeFrame]
 * helpers below speak an older 1-byte-variant dialect that is **not**
 * bincode-compatible and has no *reachable* callers ([decodeFrame] is reached
 * only from [MirrorQuicServer.handleControlEvent], which itself has none —
 * documented tech debt from G0, docs/Mirror_View_Plan.md; do not re-wire them
 * without aligning them to the bincode layout first).
 *
 * Wire format: [4B LE payload length][bincode Frame] —
 * Rust bincode 1.x default config (little-endian, fixed-width integers).
 */
object FrameCodec {
    private const val LENGTH_PREFIX_SIZE = 4
    private const val MAX_FRAME_SIZE = 4 * 1024 * 1024

    // FrameType variant indices (matches Rust enum declaration order)
    const val FT_HANDSHAKE: Byte = 0
    const val FT_VIDEO: Byte = 1
    const val FT_CONTROL: Byte = 2
    const val FT_HEARTBEAT: Byte = 3
    const val FT_ERROR: Byte = 4
    const val FT_AUDIO: Byte = 5

    // FramePayload variant indices (LEGACY 6-variant dialect — see note on
    // decodeFrame/encodeVideoFrame below. Not what the live send path writes.)
    const val FP_HANDSHAKE: Byte = 0
    const val FP_VIDEO: Byte = 1
    const val FP_AUDIO: Byte = 2
    const val FP_CONTROL: Byte = 3
    const val FP_HEARTBEAT: Byte = 4
    const val FP_ERROR: Byte = 5

    // G0 wire repair: the LIVE video path (MirrorQuicServer.buildEncryptedVideoFrame)
    // writes true Rust bincode: enum discriminants are u32 *declaration indices*
    // (FrameType::VideoFrame and FramePayload::Video are both declared first → 0),
    // and Vec<u8> lengths are u64. Asserted against the Rust vector in WireVectorTest.
    const val BINCODE_FRAME_TYPE_VIDEO: Int = 0
    const val BINCODE_PAYLOAD_VIDEO: Int = 0

    // ControlEvent variant indices (matches Rust ControlEvent declaration order:
    // Touch, Key, Scroll, Rotate, Rekey — there is no Text variant).
    const val CE_TOUCH: Byte = 0
    const val CE_KEY: Byte = 1
    const val CE_SCROLL: Byte = 2
    const val CE_ROTATE: Byte = 3
    const val CE_REKEY: Byte = 4

    // TouchAction variant indices
    const val TA_DOWN: Byte = 0
    const val TA_UP: Byte = 1
    const val TA_MOVE: Byte = 2
    const val TA_CANCEL: Byte = 3

    // KeyAction variant indices
    const val KA_DOWN: Byte = 0
    const val KA_UP: Byte = 1

    // Codec variant indices
    const val CODEC_H264: Byte = 0
    const val CODEC_OPUS: Byte = 1

    /**
     * Encode a video frame into wire bytes: [4B LE length][bincode Frame].
     */
    fun encodeVideoFrame(
        seq: Long,
        timestampUs: Long,
        streamId: Int,
        width: Int,
        height: Int,
        isKeyframe: Boolean,
        data: ByteArray
    ): ByteArray {
        // Build the bincode Frame payload (without length prefix)
        val payload = buildVideoPayload(seq, timestampUs, streamId, width, height, isKeyframe, data)
        return wrapWithLengthPrefix(payload)
    }

    /**
     * Encode a heartbeat frame.
     */
    fun encodeHeartbeat(
        seq: Long,
        timestampUs: Long,
        streamId: Int
    ): ByteArray {
        val payload = buildHeartbeatPayload(seq, timestampUs, streamId)
        return wrapWithLengthPrefix(payload)
    }

    /**
     * Decode a control event from wire bytes (after length prefix has been stripped).
     * Returns the raw bincode bytes of the FramePayload for manual parsing.
     */
    fun decodeFrameTypeAndPayload(frameBytes: ByteArray): Pair<Byte, ByteArray> {
        if (frameBytes.size < 1) throw IllegalArgumentException("Frame too short")
        val frameType = frameBytes[0]
        // Return frame type and remaining bytes (fields + payload)
        return Pair(frameType, frameBytes.copyOfRange(1, frameBytes.size))
    }

    /**
     * Decode a Frame from raw bincode bytes (without length prefix).
     */
    fun decodeFrame(bincodeBytes: ByteArray): DecodedFrame {
        val buf = ByteBuffer.wrap(bincodeBytes).order(ByteOrder.LITTLE_ENDIAN)

        // Frame fields
        val frameType = buf.get()
        val seq = buf.long
        val timestampUs = buf.long
        val streamId = buf.int

        // FramePayload enum variant
        val payloadVariant = buf.get()

        return when (payloadVariant) {
            FP_CONTROL -> {
                val controlVariant = buf.get()
                when (controlVariant) {
                    CE_TOUCH -> {
                        val pointerId = buf.int
                        val action = buf.get()
                        val x = buf.float
                        val y = buf.float
                        val pressure = buf.float
                        val ts = buf.long
                        DecodedFrame.Frame(
                            frameType, seq, timestampUs, streamId,
                            DecodedFrame.Payload.Control(
                                DecodedFrame.ControlEvent.Touch(
                                    pointerId, action, x, y, pressure, ts
                                )
                            )
                        )
                    }
                    CE_KEY -> {
                        val keycode = buf.int
                        val action = buf.get()
                        // Option<char>: 0=None, 1=Some(u32)
                        val hasChar = buf.get()
                        val character = if (hasChar == 1.toByte()) buf.int else null
                        val modifiers = buf.int
                        val ts = buf.long
                        DecodedFrame.Frame(
                            frameType, seq, timestampUs, streamId,
                            DecodedFrame.Payload.Control(
                                DecodedFrame.ControlEvent.Key(
                                    keycode, action, character, modifiers, ts
                                )
                            )
                        )
                    }
                    CE_SCROLL -> {
                        val hscroll = buf.float
                        val vscroll = buf.float
                        val ts = buf.long
                        DecodedFrame.Frame(
                            frameType, seq, timestampUs, streamId,
                            DecodedFrame.Payload.Control(
                                DecodedFrame.ControlEvent.Scroll(hscroll, vscroll, ts)
                            )
                        )
                    }
                    else -> throw IllegalArgumentException("Unknown control event variant: $controlVariant")
                }
            }
            else -> throw IllegalArgumentException("Only control frames are currently decoded, got variant: $payloadVariant")
        }
    }

    // --- Internal builders ---

    private fun buildVideoPayload(
        seq: Long,
        timestampUs: Long,
        streamId: Int,
        width: Int,
        height: Int,
        isKeyframe: Boolean,
        data: ByteArray
    ): ByteArray {
        // Frame header
        val headerSize = 1 + 8 + 8 + 4 // frameType + seq + timestampUs + streamId
        // FramePayload::Video variant index
        // VideoFrame fields: seq(8) + timestampUs(8) + codec(1) + isKeyframe(1) + width(4) + height(4)
        // Ciphertext: data len(4) + data(N) + tag(16)
        val totalSize = headerSize + 1 + 8 + 8 + 1 + 1 + 4 + 4 + 4 + data.size + 16
        val buf = ByteBuffer.allocate(totalSize).order(ByteOrder.LITTLE_ENDIAN)

        // Frame header
        buf.put(FT_VIDEO)
        buf.putLong(seq)
        buf.putLong(timestampUs)
        buf.putInt(streamId)

        // FramePayload::Video variant
        buf.put(FP_VIDEO)

        // VideoFrame
        buf.putLong(seq)
        buf.putLong(timestampUs)
        buf.put(CODEC_H264)
        buf.put(if (isKeyframe) 1.toByte() else 0.toByte())
        buf.putInt(width)
        buf.putInt(height)

        // Ciphertext { data, tag }
        buf.putInt(data.size)
        buf.put(data)
        // Tag: 16 bytes of zeros (unencrypted for now, Cycle #2 adds real encryption)
        buf.put(ByteArray(16))

        return buf.array()
    }

    private fun buildHeartbeatPayload(
        seq: Long,
        timestampUs: Long,
        streamId: Int
    ): ByteArray {
        // Frame header: frameType(1) + seq(8) + timestampUs(8) + streamId(4) = 21
        // FramePayload::Heartbeat variant(1) + Heartbeat fields
        // Heartbeat: seq(8) + timestampUs(8) + remb_bps Option(1+8) + fraction_lost(1) + cumulative_lost(4) + highest_seq(4)
        val totalSize = 21 + 1 + 8 + 8 + 1 + 8 + 1 + 4 + 4
        val buf = ByteBuffer.allocate(totalSize).order(ByteOrder.LITTLE_ENDIAN)

        // Frame header
        buf.put(FT_HEARTBEAT)
        buf.putLong(seq)
        buf.putLong(timestampUs)
        buf.putInt(streamId)

        // FramePayload::Heartbeat variant
        buf.put(FP_HEARTBEAT)

        // Heartbeat
        buf.putLong(seq)
        buf.putLong(timestampUs)
        // Option<u64>::None = 0
        buf.put(0)
        // fraction_lost = 0
        buf.put(0)
        // cumulative_lost = 0
        buf.putInt(0)
        // highest_seq = 0
        buf.putInt(0)

        return buf.array()
    }

    private fun wrapWithLengthPrefix(payload: ByteArray): ByteArray {
        val wire = ByteArray(LENGTH_PREFIX_SIZE + payload.size)
        // 4-byte LE length prefix
        wire[0] = (payload.size and 0xFF).toByte()
        wire[1] = ((payload.size shr 8) and 0xFF).toByte()
        wire[2] = ((payload.size shr 16) and 0xFF).toByte()
        wire[3] = ((payload.size shr 24) and 0xFF).toByte()
        System.arraycopy(payload, 0, wire, LENGTH_PREFIX_SIZE, payload.size)
        return wire
    }

    // --- Decoded frame data classes ---

    sealed class DecodedFrame {
        data class Frame(
            val frameType: Byte,
            val seq: Long,
            val timestampUs: Long,
            val streamId: Int,
            val payload: Payload
        ) : DecodedFrame()

        sealed class Payload {
            data class Control(val event: ControlEvent) : Payload()
        }

        sealed class ControlEvent {
            data class Touch(
                val pointerId: Int,
                val action: Byte,
                val x: Float,
                val y: Float,
                val pressure: Float,
                val timestampUs: Long
            ) : ControlEvent()

            data class Key(
                val keycode: Int,
                val action: Byte,
                val character: Int?,
                val modifiers: Int,
                val timestampUs: Long
            ) : ControlEvent()

            data class Scroll(
                val hscroll: Float,
                val vscroll: Float,
                val timestampUs: Long
            ) : ControlEvent()
        }
    }
}
