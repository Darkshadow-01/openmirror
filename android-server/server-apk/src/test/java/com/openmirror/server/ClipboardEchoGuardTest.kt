package com.openmirror.server

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ClipboardEchoGuardTest {

    @Test
    fun repeatedOutboundTextIsSuppressed() {
        val guard = ClipboardEchoGuard()
        assertTrue(guard.shouldSend("hello"))
        assertFalse(guard.shouldSend("hello"))
        assertTrue(guard.shouldSend("hello world"))
    }

    @Test
    fun echoedRemotePayloadIsDroppedWithoutRebroadcast() {
        val guard = ClipboardEchoGuard()
        assertTrue(guard.shouldSend("from-device"))
        // Desktop copies it back (echo): drop it.
        assertFalse(guard.acceptRemote("from-device"))
        // A genuinely different remote value is surfaced.
        assertTrue(guard.acceptRemote("from-desktop"))
        // ...and the device must not bounce it back either.
        assertFalse(guard.shouldSend("from-desktop"))
    }

    @Test
    fun resetClearsHistory() {
        val guard = ClipboardEchoGuard()
        assertTrue(guard.shouldSend("same"))
        guard.reset()
        assertTrue(guard.shouldSend("same"))
    }
}
