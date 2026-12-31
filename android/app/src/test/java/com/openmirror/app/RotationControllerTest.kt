package com.openmirror.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

private class FakeRotationSettings(
    var snapshot: RotationSettingsSnapshot,
) : RotationSettings {
    val writes = mutableListOf<Pair<Boolean, Int>>()
    var writeResult = true

    override fun current(): RotationSettingsSnapshot = snapshot

    override fun write(autoRotate: Boolean, userRotation: Int): Boolean {
        writes.add(autoRotate to userRotation)
        if (!writeResult) return false
        snapshot = snapshot.copy(
            autoRotate = autoRotate,
            userRotation = userRotation,
            displayRotation = userRotation,
        )
        return true
    }
}

class RotationControllerTest {
    @Test
    fun rotateFromAutoRotateDisablesAutoAndSetsNextQuarterTurn() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)

        val result = controller.rotateClockwise(90)

        assertEquals(RotationResult.Applied(1), result)
        assertEquals(listOf(false to 1), settings.writes)
        assertEquals(1, settings.snapshot.userRotation)
        assertEquals(false, settings.snapshot.autoRotate)
        assertEquals(1, settings.snapshot.displayRotation)
    }

    @Test
    fun rotateStartsFromCurrentDisplayRotationAndWraps() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = false,
                userRotation = 3,
                displayRotation = 3,
            ),
        )
        val controller = RotationController(settings)

        assertEquals(RotationResult.Applied(0), controller.rotateClockwise(90))
        assertEquals(0, settings.snapshot.displayRotation)

        settings.snapshot = settings.snapshot.copy(displayRotation = 1, userRotation = 1)
        assertEquals(RotationResult.Applied(0), controller.rotateClockwise(270))
        assertEquals(0, settings.snapshot.userRotation)
    }

    @Test
    fun notPermittedReportsFailureWithoutWritingSettings() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = false,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val results = mutableListOf<RotationResult>()
        val controller = RotationController(settings) { results.add(it) }

        val result = controller.rotateClockwise(90)

        assertEquals(RotationResult.NotPermitted, result)
        assertEquals(listOf(RotationResult.NotPermitted), results)
        assertTrue(settings.writes.isEmpty())
    }

    @Test
    fun rejectsDegreesThatAreNotQuarterTurns() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = false,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)

        assertEquals(RotationResult.InvalidDegrees(45), controller.rotateClockwise(45))
        assertTrue(settings.writes.isEmpty())
    }

    @Test
    fun writeFailureIsReportedHonestly() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        settings.writeResult = false
        val controller = RotationController(settings)

        assertEquals(RotationResult.WriteFailed(1), controller.rotateClockwise(90))
        assertEquals(listOf(false to 1), settings.writes)
    }
}
