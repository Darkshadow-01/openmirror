package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Ticket #95 contract: physical display changes resize both encoders and
 * virtual displays, desktop Rotate reaches the shell-UID helper over both USB
 * and LAN, and the helper applies the absolute user rotation through settings.
 */
class RotationContractTest {

    @Test
    fun rotationValidationAndEvenDimensionsAreBounded() {
        assertTrue(isValidRotation(0))
        assertTrue(isValidRotation(3))
        assertFalse(isValidRotation(-1))
        assertFalse(isValidRotation(4))
        assertFalse(isValidRotation(90))

        assertEquals(2, evenDimension(0))
        assertEquals(2, evenDimension(1))
        assertEquals(1080, evenDimension(1080))
        assertEquals(1080, evenDimension(1081))

        assertEquals(
            listOf(
                listOf("settings", "put", "system", "accelerometer_rotation", "0"),
                listOf("settings", "put", "system", "user_rotation", "1"),
            ),
            rotationSettingsCommands(1),
        )
        assertTrue(rotationSettingsCommands(-1).isEmpty())
        assertTrue(rotationSettingsCommands(4).isEmpty())
    }

    @Test
    fun screenCaptureDetectsDisplayChangesAndResizesEncodersAndDisplays() {
        val src = serverApkSource("src/main/java/com/openmirror/server/ScreenCapture.kt")
        assertTrue(src.contains("DisplayManager.DisplayListener"))
        assertTrue(src.contains("registerDisplayListener(displayListener"))
        assertTrue(src.contains("unregisterDisplayListener(displayListener"))
        assertTrue(src.contains("getRealMetrics(metrics)"))
        assertTrue(src.contains("encoder.reconfigure(width, height)"))
        assertTrue(src.contains("virtualDisplay?.resize(width, height, densityDpi)"))
        assertTrue(src.contains("f.setTarget(encoder, encoder.encoderSurface, encoder.width, encoder.height)"))
    }

    @Test
    fun android14ProjectionUsesOneVirtualDisplayAndFailsClosed() {
        val capture = serverApkSource("src/main/java/com/openmirror/server/ScreenCapture.kt")
        assertEquals(1, Regex("mediaProjection\\.createVirtualDisplay\\(").findAll(capture).count())
        val service = serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")
        assertTrue(service.contains("if (!cap.start())"))
        val fg = service.indexOf("FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION")
        val projection = service.indexOf("getMediaProjection(resultCode, data)")
        assertTrue(fg in 0 until projection)
        assertTrue(service.contains("return START_NOT_STICKY"))
    }

    @Test
    fun encoderReconfiguresDynamicallyPreservingBitrateAndCallbacks() {
        val src = serverApkSource("src/main/java/com/openmirror/server/H264Encoder.kt")
        val start = src.indexOf("private fun startCodec(")
        val end = src.indexOf("@Synchronized\n    fun stop()")
        val codecSetup = src.substring(start, end)
        assertTrue(codecSetup.contains("candidate.bitrateKbps * 1000"))
        assertTrue(src.contains("fun reconfigure(newWidth: Int, newHeight: Int)"))
        assertTrue(src.contains("if (w == sourceWidth && h == sourceHeight && mediaCodec != null) return"))
        assertTrue(src.contains("sourceWidth = w\n        sourceHeight = h\n        releaseCodec()\n        if (start())"))
        assertTrue(src.contains("codec !== this@H264Encoder.mediaCodec"))
    }

    @Test
    fun usbAndLanRotateReachTheShellInjector() {
        val socket = serverApkSource("src/main/java/com/openmirror/server/SocketServer.kt")
        val dispatch = socket.substring(
            socket.indexOf("private fun dispatchControlEvent("),
            socket.indexOf("private fun handleRekey("),
        )
        assertTrue(dispatch.contains("0, 1, 2, 3, 6, 7, 8, 9, 10 ->"))
        assertTrue(dispatch.contains("InjectorBridge.send(command)"))
        assertFalse(dispatch.contains("not implemented"))
        assertFalse(dispatch.contains("not handled on device"))

        val lan = serverApkSource("src/main/java/com/openmirror/server/LanControl.kt")
        assertTrue(lan.contains("return parseInjectionCommand(plaintext)"))
        val protocol = serverApkSource("src/main/java/com/openmirror/server/InjectorProtocol.kt")
        assertTrue(protocol.contains("data class Rotate(val rotation: Int)"))
        assertTrue(protocol.contains("3 -> { // Rotate"))
        assertTrue(protocol.contains("if (!isValidRotation(rotation)) return null"))
    }

    @Test
    fun helperAppliesRotationCommandsForValidatedRotate() {
        val main = serverApkSource("src/main/java/com/openmirror/server/InjectorMain.kt")
        assertTrue(main.contains("is InjectionCommand.Rotate ->"))
        assertTrue(main.contains("DisplayRotation.apply(command.rotation)"))
        val rotation = serverApkSource("src/main/java/com/openmirror/server/DisplayRotation.kt")
        assertTrue(rotation.contains("rotationSettingsCommands(rotation)"))
        assertTrue(rotation.contains("ProcessBuilder(command)"))
        val pure = serverApkSource("src/main/java/com/openmirror/server/Rotation.kt")
        assertTrue(pure.contains("\"user_rotation\""))
        assertTrue(pure.contains("\"accelerometer_rotation\""))
    }
}
