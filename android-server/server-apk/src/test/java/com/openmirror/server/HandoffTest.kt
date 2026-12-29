package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HandoffTest {

    @Test
    fun ackRoundTripsAndRejectsMalformedBytes() {
        val ack = HandoffAck(0x1122334455667788L, HandoffTransport.LAN, true)
        val encoded = encodeHandoffAck(ack)
        assertNotNull(encoded)
        val bytes = encoded!!
        assertEquals(HANDOFF_ACK_LEN, bytes.size)
        assertEquals(ack, decodeHandoffAck(bytes))

        assertNull(decodeHandoffAck(bytes.copyOfRange(0, HANDOFF_ACK_LEN - 1)))
        assertNull(decodeHandoffAck(bytes + byteArrayOf(0)))
        assertNull(decodeHandoffAck(bytes.copyOf().also { it[0] = 2 }))
        assertNull(decodeHandoffAck(bytes.copyOf().also { it[1] = 5 }))
        assertNull(decodeHandoffAck(bytes.copyOf().also { it[2] = 2 }))
        val negativeId = ack.copy(sessionId = -1)
        assertNull(encodeHandoffAck(negativeId))
    }

    @Test
    fun stateMachineFollowsDocumentedDiagramAndPreservesSession() {
        val sm = HandoffStateMachine(77)
        assertEquals(HandoffState.IDLE, sm.state)

        assertTrue(sm.onUsbConnected())
        assertEquals(HandoffState.USB_ACTIVE, sm.state)
        assertFalse(sm.onUsbConnected())

        // USB unplugged while LAN is reachable → lan_fallback.
        assertTrue(sm.onUsbLost(lanReachable = true))
        assertEquals(HandoffState.LAN_FALLBACK, sm.state)
        assertFalse(sm.onUsbLost(lanReachable = true))

        // USB plugged back → promoting_usb, completed only when trusted.
        assertTrue(sm.onUsbConnected())
        assertEquals(HandoffState.PROMOTING_USB, sm.state)
        assertTrue(sm.onPromoted(trusted = false))
        assertEquals(HandoffState.LAN_FALLBACK, sm.state)

        assertTrue(sm.onUsbConnected())
        assertTrue(sm.onPromoted(trusted = true))
        assertEquals(HandoffState.USB_ACTIVE, sm.state)
        assertEquals(77L, sm.sessionId)
        assertEquals(77L, sm.ack(HandoffTransport.USB, true).sessionId)
    }

    @Test
    fun usbLossWithoutLanOrLanLossFallsToIdle() {
        val sm = HandoffStateMachine(5)
        assertFalse(sm.onUsbLost(lanReachable = true))
        assertTrue(sm.onUsbConnected())
        assertTrue(sm.onUsbLost(lanReachable = false))
        assertEquals(HandoffState.IDLE, sm.state)

        assertTrue(sm.onUsbConnected())
        assertTrue(sm.onUsbLost(lanReachable = true))
        assertTrue(sm.onLanUnreachable())
        assertEquals(HandoffState.IDLE, sm.state)
        assertFalse(sm.onLanUnreachable())
    }
}
