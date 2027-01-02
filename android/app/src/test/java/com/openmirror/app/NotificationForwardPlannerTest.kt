package com.openmirror.app

import com.openmirror.protocol.NOTIFICATION_VERSION
import com.openmirror.protocol.NotificationPayload
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NotificationForwardPlannerTest {
    private val planner = NotificationForwardPlanner("com.openmirror.app")

    private fun candidate(
        key: String = "key-1",
        packageName: String = "com.example.chat",
        appLabel: String = "Messages",
        title: String = "Alex",
        text: String = "Dinner at 7?",
        ongoing: Boolean = false,
        foregroundService: Boolean = false,
        groupSummary: Boolean = false,
    ) = NotificationCandidate(
        packageName = packageName,
        key = key,
        appLabel = appLabel,
        title = title,
        text = text,
        ongoing = ongoing,
        foregroundService = foregroundService,
        groupSummary = groupSummary,
    )

    @Test
    fun eligibleNewNotificationWhileConnectedProducesMinimalPayload() {
        val payload = planner.onPosted(candidate(), sessionReady = true)

        assertEquals(
            NotificationPayload(
                version = NOTIFICATION_VERSION,
                appLabel = "Messages",
                title = "Alex",
                text = "Dinner at 7?",
            ),
            payload,
        )
    }

    @Test
    fun ownNotificationIsSkipped() {
        assertNull(
            planner.onPosted(candidate(packageName = "com.openmirror.app"), sessionReady = true),
        )
    }

    @Test
    fun ongoingNotificationIsSkipped() {
        assertNull(planner.onPosted(candidate(ongoing = true), sessionReady = true))
    }

    @Test
    fun foregroundServiceNotificationIsSkipped() {
        assertNull(planner.onPosted(candidate(foregroundService = true), sessionReady = true))
    }

    @Test
    fun groupSummaryNotificationIsSkipped() {
        assertNull(planner.onPosted(candidate(groupSummary = true), sessionReady = true))
    }

    @Test
    fun updateOfExistingNotificationIsSkippedAndRemovalReleasesKey() {
        assertEquals("Dinner at 7?", planner.onPosted(candidate(), sessionReady = true)?.text)

        assertNull(planner.onPosted(candidate(text = "Dinner at 8?"), sessionReady = true))

        planner.onRemoved("key-1")
        assertEquals("New alert", planner.onPosted(candidate(text = "New alert"), sessionReady = true)?.text)
    }

    @Test
    fun seenKeysStayBoundedWhenRemovalCallbacksAreMissed() {
        for (i in 0 until 512) {
            assertNull(planner.onPosted(candidate(key = "key-$i"), sessionReady = false))
        }
        assertNull(planner.onPosted(candidate(key = "key-0", text = "Updated"), sessionReady = true))

        assertNull(planner.onPosted(candidate(key = "overflow"), sessionReady = false))
        assertNull(planner.onPosted(candidate(key = "key-511", text = "Updated"), sessionReady = true))
        assertEquals(
            "Reused",
            planner.onPosted(candidate(key = "key-0", text = "Reused"), sessionReady = true)?.text,
        )
    }

    @Test
    fun notificationsPostedBeforeConnectAreNotBackfilled() {
        assertNull(planner.onPosted(candidate(key = "old"), sessionReady = false))
        assertNull(planner.onPosted(candidate(key = "old", text = "Updated"), sessionReady = true))

        val fresh = planner.onPosted(candidate(key = "new"), sessionReady = true)
        assertEquals("Dinner at 7?", fresh?.text)
    }
}
