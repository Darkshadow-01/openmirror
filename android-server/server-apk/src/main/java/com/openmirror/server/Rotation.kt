package com.openmirror.server

/**
 * Pure rotation helpers shared by the capture pipeline and the rotate
 * command paths. Rotation values are clockwise quarter-turns matching
 * Android `Settings.System.USER_ROTATION` (0..=3).
 */
internal fun isValidRotation(rotation: Int): Boolean = rotation in 0..3

/** H.264 encoder dimensions must be positive and even. */
internal fun evenDimension(value: Int): Int = when {
    value <= 1 -> 2
    value % 2 == 0 -> value
    else -> value - 1
}

/**
 * Shell-UID helper commands that disable auto-rotate and set the absolute
 * user rotation. Returns an empty list for an invalid rotation so callers
 * fail closed before spawning anything.
 */
internal fun rotationSettingsCommands(rotation: Int): List<List<String>> =
    if (!isValidRotation(rotation)) {
        emptyList()
    } else {
        listOf(
            listOf("settings", "put", "system", "accelerometer_rotation", "0"),
            listOf("settings", "put", "system", "user_rotation", rotation.toString()),
        )
    }
