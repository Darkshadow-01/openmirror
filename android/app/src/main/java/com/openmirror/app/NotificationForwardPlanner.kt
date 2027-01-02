package com.openmirror.app

import com.openmirror.protocol.NOTIFICATION_VERSION
import com.openmirror.protocol.NotificationPayload

/** Android-framework-free view of one posted notification for eligibility tests. */
data class NotificationCandidate(
    val packageName: String,
    val key: String,
    val appLabel: String,
    val title: String,
    val text: String,
    val ongoing: Boolean = false,
    val foregroundService: Boolean = false,
    val groupSummary: Boolean = false,
)

/**
 * Decides which newly posted notifications become Mirror Notifications.
 * Seen keys are remembered even while disconnected so updates to notifications that existed
 * before the session connected are never mistaken for new posts.
 * The seen set is bounded so missed removal callbacks cannot grow memory without limit.
 */
class NotificationForwardPlanner(private val ownPackageName: String) {
    private val seenKeys = LinkedHashSet<String>()

    @Synchronized
    fun onPosted(candidate: NotificationCandidate, sessionReady: Boolean): NotificationPayload? {
        if (candidate.key in seenKeys) return null
        if (seenKeys.size >= MAX_SEEN_KEYS) {
            seenKeys.remove(seenKeys.first())
        }
        seenKeys.add(candidate.key)
        if (!sessionReady) return null
        if (candidate.packageName == ownPackageName) return null
        if (candidate.ongoing || candidate.foregroundService || candidate.groupSummary) return null
        return NotificationPayload(
            version = NOTIFICATION_VERSION,
            appLabel = candidate.appLabel,
            title = candidate.title,
            text = candidate.text,
        )
    }

    @Synchronized
    fun onRemoved(key: String) {
        seenKeys.remove(key)
    }

    companion object {
        const val MAX_SEEN_KEYS = 512
    }
}
