package com.openmirror.app

import android.app.Notification
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import com.openmirror.protocol.NotificationPayload

/**
 * Process-wide bridge from the notification listener to the active Companion controller.
 * The planner lives for the process lifetime so keys stay seen while the Activity is absent
 * or being recreated.
 */
object MirrorNotificationBridge {
    @Volatile private var planner: NotificationForwardPlanner? = null
    @Volatile var onNotification: ((NotificationPayload) -> Unit)? = null

    fun initialize(ownPackageName: String) {
        if (planner != null) return
        synchronized(this) {
            if (planner == null) planner = NotificationForwardPlanner(ownPackageName)
        }
    }

    fun onPosted(candidate: NotificationCandidate) {
        val payload = planner?.onPosted(candidate, sessionReady = true) ?: return
        onNotification?.invoke(payload)
    }

    /** Marks an already-active notification seen without forwarding it. */
    fun seed(candidate: NotificationCandidate) {
        planner?.onPosted(candidate, sessionReady = false)
    }

    fun onRemoved(key: String) {
        planner?.onRemoved(key)
    }
}

/** Optional notification access: forwards newly posted notifications through the controller. */
class MirrorNotificationListenerService : NotificationListenerService() {
    override fun onCreate() {
        super.onCreate()
        MirrorNotificationBridge.initialize(packageName)
    }

    override fun onListenerConnected() {
        super.onListenerConnected()
        val active = runCatching { activeNotifications }.getOrNull() ?: return
        for (sbn in active) {
            MirrorNotificationBridge.seed(candidateFor(sbn))
        }
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        MirrorNotificationBridge.onPosted(candidateFor(sbn))
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        MirrorNotificationBridge.onRemoved(sbn.key)
    }

    private fun candidateFor(sbn: StatusBarNotification): NotificationCandidate {
        val notification = sbn.notification
        val extras = notification.extras
        val title = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        val text = extras.getCharSequence(Notification.EXTRA_TEXT)?.toString()
            ?: extras.getCharSequence(Notification.EXTRA_BIG_TEXT)?.toString().orEmpty()
        val appLabel = try {
            val info = packageManager.getApplicationInfo(sbn.packageName, 0)
            packageManager.getApplicationLabel(info).toString()
        } catch (_: Exception) {
            sbn.packageName
        }
        val flags = notification.flags
        return NotificationCandidate(
            packageName = sbn.packageName,
            key = sbn.key,
            appLabel = appLabel,
            title = title,
            text = text,
            ongoing = (flags and Notification.FLAG_ONGOING_EVENT) != 0,
            foregroundService = (flags and Notification.FLAG_FOREGROUND_SERVICE) != 0,
            groupSummary = (flags and Notification.FLAG_GROUP_SUMMARY) != 0,
        )
    }
}
