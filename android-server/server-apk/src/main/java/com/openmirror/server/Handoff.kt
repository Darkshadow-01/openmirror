package com.openmirror.server

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Phase 2e USB ↔ LAN handoff ack + state machine (PHASE_2 §2).
 *
 * The state machine mirrors the documented diagram and preserves the active
 * session id across transitions. The ack is a small handshake-stream message:
 * `[1B version=1][1B transport][1B accepted][8B LE session_id]`.
 *
 * Rust does not define a handoff frame type yet; [LAN_FRAME_TYPE_HANDOFF_ACK]
 * is the next append-only value (`0x10`) and is marked pending a Rust-side
 * contract pin in docs/PHASE_2_LAN_PROTOCOL.md §3.2.
 *
 * Pure JVM so the codec and transitions are unit-tested.
 */
internal const val LAN_FRAME_TYPE_HANDOFF_ACK: Int = 0x10
internal const val HANDOFF_ACK_VERSION: Int = 1
internal const val HANDOFF_ACK_LEN: Int = 11

internal enum class HandoffTransport(val code: Int) {
    USB(0),
    LAN(1),
    ;

    companion object {
        fun fromCode(code: Int): HandoffTransport? = values().firstOrNull { it.code == code }
    }
}

internal data class HandoffAck(
    val sessionId: Long,
    val transport: HandoffTransport,
    val accepted: Boolean,
)

internal fun encodeHandoffAck(ack: HandoffAck): ByteArray? {
    if (ack.sessionId < 0) return null
    return ByteBuffer.allocate(HANDOFF_ACK_LEN)
        .order(ByteOrder.LITTLE_ENDIAN)
        .put(HANDOFF_ACK_VERSION.toByte())
        .put(ack.transport.code.toByte())
        .put(if (ack.accepted) 1 else 0)
        .putLong(ack.sessionId)
        .array()
}

internal fun decodeHandoffAck(data: ByteArray): HandoffAck? {
    if (data.size != HANDOFF_ACK_LEN) return null
    val buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
    if (buf.get().toInt() != HANDOFF_ACK_VERSION) return null
    val transport = HandoffTransport.fromCode(buf.get().toInt()) ?: return null
    val accepted = when (buf.get().toInt()) {
        0 -> false
        1 -> true
        else -> return null
    }
    val sessionId = buf.long
    if (sessionId < 0) return null
    return HandoffAck(sessionId, transport, accepted)
}

internal enum class HandoffState {
    IDLE,
    USB_ACTIVE,
    LAN_FALLBACK,
    PROMOTING_USB,
}

/**
 * Transport selection state machine. Every transition returns true when the
 * state changed; the session id is never modified.
 */
internal class HandoffStateMachine(val sessionId: Long) {
    var state: HandoffState = HandoffState.IDLE
        private set

    @Synchronized
    fun onUsbConnected(): Boolean = when (state) {
        HandoffState.IDLE -> transition(HandoffState.USB_ACTIVE)
        HandoffState.LAN_FALLBACK -> transition(HandoffState.PROMOTING_USB)
        else -> false
    }

    @Synchronized
    fun onUsbLost(lanReachable: Boolean): Boolean = when (state) {
        HandoffState.USB_ACTIVE ->
            transition(if (lanReachable) HandoffState.LAN_FALLBACK else HandoffState.IDLE)
        HandoffState.PROMOTING_USB ->
            transition(if (lanReachable) HandoffState.LAN_FALLBACK else HandoffState.IDLE)
        else -> false
    }

    @Synchronized
    fun onPromoted(trusted: Boolean): Boolean = when (state) {
        HandoffState.PROMOTING_USB ->
            transition(if (trusted) HandoffState.USB_ACTIVE else HandoffState.LAN_FALLBACK)
        else -> false
    }

    @Synchronized
    fun onLanUnreachable(): Boolean = when (state) {
        HandoffState.LAN_FALLBACK -> transition(HandoffState.IDLE)
        else -> false
    }

    @Synchronized
    fun ack(transport: HandoffTransport, accepted: Boolean): HandoffAck =
        HandoffAck(sessionId, transport, accepted)

    private fun transition(next: HandoffState): Boolean {
        state = next
        return true
    }
}
