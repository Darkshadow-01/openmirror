package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Android LAN control receive/dispatch contract (#82): a decrypted
 * ControlEvent reaches the shell-UID injector only after the session is
 * authorized (TOFU/SAS), CAPABILITY_CONTROL was negotiated, the envelope is
 * epoch 0 / frame type 0x03, and the replay window accepted the sequence.
 */
class LanControlDispatchTest {

    @Test
    fun authorizedSessionDecodesTouchKeyAndScrollForInjector() {
        val caps = CAPABILITY_CONTROL or CAPABILITY_CLIPBOARD
        assertEquals(
            InjectionCommand.Touch(action = 2, x = 10.5f, y = 20.5f),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = touchPayload(),
            ),
        )
        assertEquals(
            InjectionCommand.Key(keycode = 4, action = 1),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = keyPayload(keycode = 4, action = 1),
            ),
        )
        assertEquals(
            InjectionCommand.Key(keycode = 187, action = 0, character = "é", modifiers = 0x1),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = keyPayload(keycode = 187, action = 0, char = "é", modifiers = 0x1),
            ),
        )
        assertEquals(
            InjectionCommand.Scroll(hscroll = 0f, vscroll = -1f),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = scrollPayload(),
            ),
        )
        assertEquals(
            InjectionCommand.Text("héllo 🚀"),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = textPayload("héllo 🚀"),
            ),
        )
        assertEquals(
            InjectionCommand.MultiTouch(
                listOf(
                    TouchPointer(0, 2, 100f, 200f, 0.75f),
                    TouchPointer(1, 2, 300f, 400f, 0.5f),
                ),
            ),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = multiTouchPayload(),
            ),
        )
        assertEquals(
            InjectionCommand.DeviceControl(DEVICE_CONTROL_SCREEN_OFF),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = deviceControlPayload(DEVICE_CONTROL_SCREEN_OFF),
            ),
        )
        assertEquals(
            InjectionCommand.DeviceControl(DEVICE_CONTROL_VOLUME_UP),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = deviceControlPayload(DEVICE_CONTROL_VOLUME_UP),
            ),
        )
        assertEquals(
            InjectionCommand.Rotate(rotation = 1),
            parseLanControlCommand(
                authorized = true,
                capabilities = caps,
                epoch = 0,
                frameType = FRAME_TYPE_CONTROL_EVENT,
                plaintext = rotatePayload(1),
            ),
        )
    }

    @Test
    fun authorizedSessionDecodesInputModeAndRelativeMouseBehindGates() {
        val caps = CAPABILITY_CONTROL
        val mode = ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(9).putInt(INPUT_MODE_UHID).putLong(1L).array()
        val mouse = ByteBuffer.allocate(17).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(10).putShort(-12).putShort(34).put(0x15.toByte()).putLong(1L).array()
        assertEquals(
            InjectionCommand.InputMode(INPUT_MODE_UHID),
            parseLanControlCommand(true, caps, 0, FRAME_TYPE_CONTROL_EVENT, mode),
        )
        assertEquals(
            InjectionCommand.RelativeMouse(-12, 34, 0x15),
            parseLanControlCommand(true, caps, 0, FRAME_TYPE_CONTROL_EVENT, mouse),
        )
        assertNull(parseLanControlCommand(false, caps, 0, FRAME_TYPE_CONTROL_EVENT, mode))
        assertNull(
            parseLanControlCommand(
                true,
                CAPABILITY_VIDEO,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                mouse,
            ),
        )
        assertNull(
            parseLanControlCommand(true, caps, 1, FRAME_TYPE_CONTROL_EVENT, mode),
        )
        assertNull(
            parseLanControlCommand(
                true,
                caps,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                mode.copyOf(mode.size - 1),
            ),
        )
    }

    @Test
    fun preTrustUnnegotiatedWrongEnvelopeAndMalformedAreRejected() {
        val caps = CAPABILITY_CONTROL
        val touch = touchPayload()

        assertNull(
            "pre-trust session",
            parseLanControlCommand(false, caps, 0, FRAME_TYPE_CONTROL_EVENT, touch),
        )
        assertNull(
            "control capability not negotiated",
            parseLanControlCommand(
                true,
                CAPABILITY_VIDEO or CAPABILITY_CLIPBOARD,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                touch,
            ),
        )
        assertNull(
            "nonzero epoch on LAN",
            parseLanControlCommand(true, caps, 1, FRAME_TYPE_CONTROL_EVENT, touch),
        )
        assertNull(
            "wrong frame type",
            parseLanControlCommand(true, caps, 0, FRAME_TYPE_AUDIO, touch),
        )
        assertNull(
            "truncated event",
            parseLanControlCommand(
                true,
                caps,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                touch.copyOf(touch.size - 1),
            ),
        )
        assertNull(
            "non-injection variant",
            parseLanControlCommand(
                true,
                caps,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN).putInt(5).array(),
            ),
        )
        assertNull(
            "oversized text",
            parseLanControlCommand(
                true,
                caps,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                textPayload("a".repeat(TEXT_INPUT_MAX_BYTES + 1)),
            ),
        )
        assertNull(
            "malformed text",
            parseLanControlCommand(
                true,
                caps,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                ByteBuffer.allocate(14).order(ByteOrder.LITTLE_ENDIAN)
                    .putInt(6).putLong(2).put(byteArrayOf(0xC3.toByte(), 0x28)).array(),
            ),
        )
        // MultiTouch variant 7 is also behind the same trust/capability/epoch gates.
        val multiTouch = multiTouchPayload()
        assertNull(
            "pre-trust multi-touch",
            parseLanControlCommand(false, caps, 0, FRAME_TYPE_CONTROL_EVENT, multiTouch),
        )
        assertNull(
            "unnegotiated multi-touch",
            parseLanControlCommand(
                true,
                CAPABILITY_VIDEO or CAPABILITY_CLIPBOARD,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                multiTouch,
            ),
        )
        assertNull(
            "nonzero-epoch multi-touch",
            parseLanControlCommand(true, caps, 1, FRAME_TYPE_CONTROL_EVENT, multiTouch),
        )
        assertNull(
            "wrong-frame-type multi-touch",
            parseLanControlCommand(true, caps, 0, FRAME_TYPE_AUDIO, multiTouch),
        )
        assertNull(
            "truncated multi-touch",
            parseLanControlCommand(
                true,
                caps,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                multiTouch.copyOf(multiTouch.size - 1),
            ),
        )
        assertNull(
            "pre-trust device control",
            parseLanControlCommand(false, caps, 0, FRAME_TYPE_CONTROL_EVENT, deviceControlPayload(DEVICE_CONTROL_POWER)),
        )
        assertNull(
            "unnegotiated device control",
            parseLanControlCommand(
                true,
                CAPABILITY_VIDEO,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                deviceControlPayload(DEVICE_CONTROL_POWER),
            ),
        )
        assertNull(
            "malformed device control",
            parseLanControlCommand(
                true,
                caps,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                deviceControlPayload(DEVICE_CONTROL_ACTION_COUNT),
            ),
        )
        assertNull(
            "malformed rotate",
            parseLanControlCommand(
                true,
                caps,
                0,
                FRAME_TYPE_CONTROL_EVENT,
                rotatePayload(4),
            ),
        )
        assertNull(
            "unauthorized rotate",
            parseLanControlCommand(false, caps, 0, FRAME_TYPE_CONTROL_EVENT, rotatePayload(1)),
        )
    }

    @Test
    fun replayWindowIsPerChannelMonotonicAndCommitsOnlyAfterAccept() {
        val window = LanReplayWindow()
        assertFalse("fresh channel accepts seq 0", window.isReplay(LanChannel.CONTROL, 0))
        window.commit(LanChannel.CONTROL, 0)
        assertTrue("duplicate seq rejected", window.isReplay(LanChannel.CONTROL, 0))
        assertFalse("next seq accepted", window.isReplay(LanChannel.CONTROL, 1))
        window.commit(LanChannel.CONTROL, 1)
        assertTrue("lower seq rejected", window.isReplay(LanChannel.CONTROL, 0))
        assertFalse("other channel independent", window.isReplay(LanChannel.CLIPBOARD, 0))
    }

    @Test
    fun lanDispatchWiresGateReplayAndShellInjectorInOrder() {
        val src = serverApkSource("src/main/java/com/openmirror/server/QuicLanServer.kt")
        val dispatch = src.substring(
            src.indexOf("private fun dispatch("),
            src.indexOf("private fun handleFileFrame("),
        )
        val auth = dispatch.indexOf("if (!session.isAuthorized()) return")
        val parse = dispatch.indexOf("parseControlWire(")
        val capability = dispatch.indexOf("if (!session.canUse(channel)) return")
        val replay = dispatch.indexOf("if (session.isReplay(channel, wire.seq)) return")
        val decrypt = dispatch.indexOf("openLanPayload(")
        val commit = dispatch.indexOf("session.commitSeq(channel, wire.seq)")
        val controlArm = dispatch.indexOf("LanChannel.CONTROL ->")
        val gate = dispatch.indexOf("parseLanControlCommand(")
        val send = dispatch.indexOf("InjectorBridge.send(command)")
        assertTrue("missing authorization gate", auth >= 0)
        assertTrue("authorization gate must precede decrypt", auth < parse)
        assertTrue("capability gate must precede decrypt", capability in 0 until decrypt)
        assertTrue("replay gate must precede decrypt", replay in 0 until decrypt)
        assertTrue("sequence commits only after AEAD success", decrypt < commit)
        assertTrue("control arm must exist", controlArm > commit)
        assertTrue("control arm must use bounded gate", gate > controlArm)
        assertTrue("injector forward must follow gate", send > gate)
        assertTrue("LAN server must not call InputInjector directly", !src.contains("InputInjector."))
        assertTrue(
            "CONTROL channel maps to CAPABILITY_CONTROL",
            src.contains("LanChannel.CONTROL -> CAPABILITY_CONTROL"),
        )
    }

    private fun touchPayload(): ByteArray =
        ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(0).putInt(0).putInt(2).putFloat(10.5f).putFloat(20.5f)
            .putFloat(1f).putLong(1L).array()

    private fun keyPayload(
        keycode: Int,
        action: Int,
        char: String? = null,
        modifiers: Int = 0,
    ): ByteArray {
        val charBytes = char?.toByteArray(Charsets.UTF_8)
        val size = 25 + (charBytes?.size ?: 0)
        val buf = ByteBuffer.allocate(size).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(1).putInt(keycode).putInt(action)
            .put((if (charBytes == null) 0 else 1).toByte())
        if (charBytes != null) buf.put(charBytes)
        buf.putInt(modifiers).putLong(1L)
        return buf.array()
    }

    private fun scrollPayload(): ByteArray =
        ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(2).putFloat(0f).putFloat(-1f).putLong(1L).array()

    private fun deviceControlPayload(action: Int): ByteArray =
        ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(8).putInt(action).putLong(1L).array()

    private fun rotatePayload(rotation: Int): ByteArray =
        ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(3).putInt(rotation).putLong(1L).array()

    private fun textPayload(text: String): ByteArray {
        val bytes = text.toByteArray(Charsets.UTF_8)
        return ByteBuffer.allocate(12 + bytes.size).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(6).putLong(bytes.size.toLong()).put(bytes).array()
    }

    private fun multiTouchPayload(): ByteArray =
        encodeMultiTouchEvent(
            MultiTouchEvent(
                listOf(
                    TouchPointer(0, 2, 100f, 200f, 0.75f),
                    TouchPointer(1, 2, 300f, 400f, 0.5f),
                ),
                123_456L,
            ),
        )!!
}
