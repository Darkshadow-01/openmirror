package com.openmirror.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
    fun rotateCycleWrapsAndPauseRestoresPriorAutoRotateAndUserRotation() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)

        assertEquals(RotationResult.Applied(1), controller.rotateClockwise(90))
        assertEquals(RotationResult.Applied(2), controller.rotateClockwise(90))
        assertEquals(RotationResult.Applied(3), controller.rotateClockwise(90))
        assertEquals(RotationResult.Applied(0), controller.rotateClockwise(90))

        // Restore returns to the original auto-rotate and user rotation, not the last target.
        assertTrue(controller.restoreAutoRotate())
        assertEquals(listOf(false to 1, false to 2, false to 3, false to 0, true to 0), settings.writes)
        assertTrue(settings.snapshot.autoRotate)
        assertEquals(0, settings.snapshot.userRotation)

        // Restoring again is a no-op once the prior state is back.
        assertTrue(controller.restoreAutoRotate())
        assertEquals(5, settings.writes.size)
    }

    @Test
    fun autoRotateAlreadyOffStillRestoresPriorUserRotationWithoutEnablingAutoRotate() {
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
        assertTrue(controller.restoreAutoRotate())
        assertEquals(listOf(false to 0, false to 3), settings.writes)
        assertFalse(settings.snapshot.autoRotate)
        assertEquals(3, settings.snapshot.userRotation)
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
        val controller = RotationController(settings)

        assertEquals(RotationResult.NotPermitted, controller.rotateClockwise(90))
        assertTrue(settings.writes.isEmpty())
        assertTrue(controller.restoreAutoRotate())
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
    fun writeFailureIsReportedHonestlyAndDoesNotScheduleRestore() {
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
        assertTrue(controller.restoreAutoRotate())
        assertEquals(1, settings.writes.size)
        assertTrue(settings.snapshot.autoRotate)
    }

    @Test
    fun restoreFailureKeepsPendingRestoreUntilPermissionReturns() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)
        assertEquals(RotationResult.Applied(1), controller.rotateClockwise(90))

        settings.snapshot = settings.snapshot.copy(canWrite = false)
        assertFalse(controller.restoreAutoRotate())
        assertEquals(1, settings.writes.size)

        settings.snapshot = settings.snapshot.copy(canWrite = true)
        assertTrue(controller.restoreAutoRotate())
        assertEquals(listOf(false to 1, true to 0), settings.writes)
        assertTrue(settings.snapshot.autoRotate)
    }

    @Test
    fun restoreWriteFailureKeepsPendingRestoreForRetry() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)
        assertEquals(RotationResult.Applied(1), controller.rotateClockwise(90))

        settings.writeResult = false
        assertFalse(controller.restoreAutoRotate())
        assertEquals(1, settings.snapshot.userRotation)
        assertFalse(settings.snapshot.autoRotate)

        settings.writeResult = true
        assertTrue(controller.restoreAutoRotate())
        assertEquals(listOf(false to 1, true to 0, true to 0), settings.writes)
        assertTrue(settings.snapshot.autoRotate)
        assertEquals(0, settings.snapshot.userRotation)
    }

    @Test
    fun pendingRestorePreservesOriginalSnapshotAcrossAnotherRotation() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)
        assertEquals(RotationResult.Applied(1), controller.rotateClockwise(90))

        settings.writeResult = false
        assertFalse(controller.restoreAutoRotate())
        settings.writeResult = true

        assertEquals(RotationResult.Applied(2), controller.rotateClockwise(90))
        assertTrue(controller.restoreAutoRotate())
        assertEquals(
            listOf(false to 1, true to 0, false to 2, true to 0),
            settings.writes,
        )
        assertTrue(settings.snapshot.autoRotate)
        assertEquals(0, settings.snapshot.userRotation)
    }

    @Test
    fun failedRestoreRetriesWithBackoffUntilPermissionReturns() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)
        assertEquals(RotationResult.Applied(1), controller.rotateClockwise(90))
        settings.snapshot = settings.snapshot.copy(canWrite = false)

        val scheduled = mutableListOf<Pair<Long, () -> Unit>>()
        var cancels = 0
        val retry = RotationRestoreRetry(
            restore = { controller.restoreAutoRotate() },
            schedule = { delay, action -> scheduled.add(delay to action) },
            cancel = { cancels++ },
            backoff = ReconnectBackoff(500L, 30_000L) { 0 },
        )

        retry.attempt()
        assertTrue(retry.hasPending)
        assertEquals(listOf(500L), scheduled.map { it.first })

        // An explicit attempt while a retry is scheduled does not stack timers.
        retry.attempt()
        assertEquals(1, scheduled.size)

        scheduled.removeAt(0).second()
        assertTrue(retry.hasPending)
        assertEquals(listOf(1000L), scheduled.map { it.first })

        settings.snapshot = settings.snapshot.copy(canWrite = true)
        scheduled.removeAt(0).second()
        assertFalse(retry.hasPending)
        assertEquals(listOf(false to 1, true to 0), settings.writes)
        assertEquals(0, cancels)
    }

    @Test
    fun newRotationClearsPendingRetryAndResetsBackoff() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)
        assertEquals(RotationResult.Applied(1), controller.rotateClockwise(90))
        settings.snapshot = settings.snapshot.copy(canWrite = false)

        val scheduled = mutableListOf<Pair<Long, () -> Unit>>()
        var cancels = 0
        val retry = RotationRestoreRetry(
            restore = { controller.restoreAutoRotate() },
            schedule = { delay, action -> scheduled.add(delay to action) },
            cancel = { cancels++ },
            backoff = ReconnectBackoff(500L, 30_000L) { 0 },
        )

        retry.attempt()
        scheduled.removeAt(0).second()
        assertEquals(listOf(1000L), scheduled.map { it.first })

        retry.clearPending()
        assertFalse(retry.hasPending)
        assertEquals(1, cancels)

        // A stale scheduled callback after clearing is ignored.
        scheduled.removeAt(0).second()
        assertTrue(scheduled.isEmpty())
        assertFalse(settings.snapshot.autoRotate)

        // A new failure starts back at the initial delay.
        retry.attempt()
        assertTrue(retry.hasPending)
        assertEquals(listOf(500L), scheduled.map { it.first })
    }

    @Test
    fun explicitRetrySuccessCancelsScheduledRestore() {
        val settings = FakeRotationSettings(
            RotationSettingsSnapshot(
                canWrite = true,
                autoRotate = true,
                userRotation = 0,
                displayRotation = 0,
            ),
        )
        val controller = RotationController(settings)
        assertEquals(RotationResult.Applied(1), controller.rotateClockwise(90))
        settings.snapshot = settings.snapshot.copy(canWrite = false)
        val scheduled = mutableListOf<Pair<Long, () -> Unit>>()
        var cancels = 0
        val retry = RotationRestoreRetry(
            restore = { controller.restoreAutoRotate() },
            schedule = { delay, action -> scheduled.add(delay to action) },
            cancel = { cancels++ },
            backoff = ReconnectBackoff(500L, 30_000L) { 0 },
        )

        retry.attempt()
        assertEquals(1, scheduled.size)

        settings.snapshot = settings.snapshot.copy(canWrite = true)
        retry.retryIfPending()
        assertFalse(retry.hasPending)
        assertEquals(1, cancels)
        assertEquals(listOf(false to 1, true to 0), settings.writes)
        assertTrue(settings.snapshot.autoRotate)

        // A stale scheduled callback cannot repeat or undo the restore.
        scheduled.removeAt(0).second()
        assertEquals(listOf(false to 1, true to 0), settings.writes)
    }

    @Test
    fun retryIfPendingDoesNothingWithoutPendingRestore() {
        var attempts = 0
        val retry = RotationRestoreRetry(
            restore = {
                attempts++
                true
            },
            schedule = { _, _ -> },
            cancel = {},
        )

        retry.retryIfPending()
        assertEquals(0, attempts)
    }
}
