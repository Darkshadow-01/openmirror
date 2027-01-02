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
// Remembers the prior auto-rotate and user-rotation settings and restores them on session end.
class RotationController(private val settings: RotationSettings) {
    private var savedAutoRotate: Boolean? = null
    private var savedUserRotation: Int? = null

    fun rotateClockwise(degrees: Int): RotationResult {
        val normalized = ((degrees % 360) + 360) % 360
        if (normalized % 90 != 0) {
            return RotationResult.InvalidDegrees(degrees)
        }
        val snapshot = settings.current()
        if (!snapshot.canWrite) {
            return RotationResult.NotPermitted
        }
        val steps = normalized / 90
        val target = (snapshot.displayRotation.coerceIn(0, 3) + steps) % 4
        if (!settings.write(autoRotate = false, userRotation = target)) {
            return RotationResult.WriteFailed(target)
        }
        if (savedAutoRotate == null) {
            savedAutoRotate = snapshot.autoRotate
            savedUserRotation = snapshot.userRotation
        }
        return RotationResult.Applied(target)
    }

    /** Restores the auto-rotate/user-rotation state captured before Rotate overrode it. */
    fun restoreAutoRotate(): Boolean {
        val autoRotate = savedAutoRotate ?: return true
        val snapshot = settings.current()
        if (!snapshot.canWrite) return false
        val userRotation = savedUserRotation ?: snapshot.userRotation
        if (!settings.write(autoRotate = autoRotate, userRotation = userRotation)) {
            return false
        }
        savedAutoRotate = null
        savedUserRotation = null
        return true
    }
}

/** Retries a failed rotation restore with the shared bounded backoff, on the main thread. */
class RotationRestoreRetry(
    private val restore: () -> Boolean,
    private val schedule: (Long, () -> Unit) -> Unit,
    private val cancel: () -> Unit,
    private val backoff: ReconnectBackoff = ReconnectBackoff(),
) {
    @Volatile
    var hasPending: Boolean = false
        private set
    private var scheduled = false
    private var scheduledToken = 0L

    fun attempt() {
        if (restore()) {
            hasPending = false
            backoff.reset()
            cancelScheduled()
        } else {
            hasPending = true
            scheduleNext()
        }
    }

    fun retryIfPending() {
        if (hasPending) attempt()
    }

    fun clearPending() {
        hasPending = false
        backoff.reset()
        cancelScheduled()
    }

    private fun scheduleNext() {
        if (scheduled) return
        scheduled = true
        val token = ++scheduledToken
        schedule(backoff.nextDelayMs()) {
            if (!scheduled || token != scheduledToken) return@schedule
            scheduled = false
            attempt()
        }
    }

    private fun cancelScheduled() {
        if (!scheduled) return
        scheduled = false
        scheduledToken++
        cancel()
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
