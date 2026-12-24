package com.openmirror.server

// Rust FrameType::ControlEvent (USB control and LAN channel 3 payload type).
internal const val FRAME_TYPE_CONTROL_EVENT: Int = 0x03

/**
 * Per-channel monotonic sequence window for LAN data streams (epoch 0).
 * Rejects duplicate or out-of-order frames before decryption; callers commit
 * a sequence only after AEAD authentication succeeds.
 */
internal class LanReplayWindow {
    private val lastSeq = HashMap<Int, Long>()

    @Synchronized
    fun isReplay(channel: Int, seq: Long): Boolean = seq <= (lastSeq[channel] ?: -1L)

    @Synchronized
    fun commit(channel: Int, seq: Long) {
        lastSeq[channel] = seq
    }
}

/**
 * Pure gate/decoder for a decrypted LAN control-channel payload. A command
 * reaches the shell-UID injector only when the session is authorized
 * (TOFU/SAS), CAPABILITY_CONTROL was negotiated, the envelope used epoch 0
 * and ControlEvent frame type, and the payload is a bounded Touch, Key
 * (including raw keycodes and text characters/modifiers), Scroll, Rotate,
 * Text, MultiTouch (variant 7), DeviceControl (variant 8), InputMode
 * (variant 9), or RelativeMouse (variant 10) event.
 */
internal fun parseLanControlCommand(
    authorized: Boolean,
    capabilities: Int,
    epoch: Int,
    frameType: Int,
    plaintext: ByteArray,
): InjectionCommand? {
    if (!authorized) return null
    if (epoch != 0) return null
    if (capabilities and CAPABILITY_CONTROL == 0) return null
    if (frameType != FRAME_TYPE_CONTROL_EVENT) return null
    return parseInjectionCommand(plaintext)
}
