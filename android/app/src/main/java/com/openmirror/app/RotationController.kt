package com.openmirror.app

import android.content.Context
import android.hardware.display.DisplayManager
import android.provider.Settings
import android.view.Display

data class RotationSettingsSnapshot(
    val canWrite: Boolean,
    val autoRotate: Boolean,
    val userRotation: Int,
    val displayRotation: Int,
)

interface RotationSettings {
    fun current(): RotationSettingsSnapshot
    fun write(autoRotate: Boolean, userRotation: Int): Boolean
}

sealed class RotationResult {
    data class Applied(val userRotation: Int) : RotationResult()
    data object NotPermitted : RotationResult()
    data class InvalidDegrees(val degrees: Int) : RotationResult()
    data class WriteFailed(val userRotation: Int) : RotationResult()
}

// Rotates the device by writing the system rotation settings; no root, ADB, or shell.
class RotationController(
    private val settings: RotationSettings,
    private val onResult: (RotationResult) -> Unit = {},
) {
    fun rotateClockwise(degrees: Int): RotationResult {
        val normalized = ((degrees % 360) + 360) % 360
        val result = if (normalized % 90 != 0) {
            RotationResult.InvalidDegrees(degrees)
        } else {
            val snapshot = settings.current()
            if (!snapshot.canWrite) {
                RotationResult.NotPermitted
            } else {
                val steps = normalized / 90
                val target = (snapshot.displayRotation.coerceIn(0, 3) + steps) % 4
                if (settings.write(autoRotate = false, userRotation = target)) {
                    RotationResult.Applied(target)
                } else {
                    RotationResult.WriteFailed(target)
                }
            }
        }
        onResult(result)
        return result
    }
}

class AndroidRotationSettings(private val context: Context) : RotationSettings {
    override fun current(): RotationSettingsSnapshot {
        val resolver = context.contentResolver
        val autoRotate =
            Settings.System.getInt(resolver, Settings.System.ACCELEROMETER_ROTATION, 0) != 0
        val userRotation = Settings.System.getInt(resolver, Settings.System.USER_ROTATION, 0)
        val displayRotation = context.getSystemService(DisplayManager::class.java)
            ?.getDisplay(Display.DEFAULT_DISPLAY)
            ?.rotation
            ?: userRotation
        return RotationSettingsSnapshot(
            canWrite = Settings.System.canWrite(context),
            autoRotate = autoRotate,
            userRotation = userRotation,
            displayRotation = displayRotation,
        )
    }

    override fun write(autoRotate: Boolean, userRotation: Int): Boolean = runCatching {
        val resolver = context.contentResolver
        // Set the target orientation first, then lock auto-rotate so the display keeps it.
        if (!Settings.System.putInt(resolver, Settings.System.USER_ROTATION, userRotation)) {
            return@runCatching false
        }
        Settings.System.putInt(
            resolver,
            Settings.System.ACCELEROMETER_ROTATION,
            if (autoRotate) 1 else 0,
        )
    }.getOrDefault(false)
}
