package com.openmirror.server

import android.util.Log

/**
 * Applies a desktop Rotate command with the shell UID's settings access.
 * The system rotation change then drives the physical display listener in
 * [ScreenCapture], which resizes the encoders and virtual displays.
 */
object DisplayRotation {
    private const val TAG = "OpenMirrorRotation"

    fun apply(rotation: Int): Boolean {
        val commands = rotationSettingsCommands(rotation)
        if (commands.isEmpty()) {
            Log.w(TAG, "invalid rotation: $rotation")
            return false
        }
        return try {
            for (command in commands) {
                val process = ProcessBuilder(command).redirectErrorStream(true).start()
                process.inputStream.use { it.readBytes() }
                val exit = process.waitFor()
                if (exit != 0) {
                    Log.w(TAG, "rotation command failed exit=$exit")
                    return false
                }
            }
            Log.i(TAG, "applied device rotation=$rotation")
            true
        } catch (e: Exception) {
            Log.w(TAG, "rotation apply failed: ${e.javaClass.simpleName}")
            false
        }
    }
}
