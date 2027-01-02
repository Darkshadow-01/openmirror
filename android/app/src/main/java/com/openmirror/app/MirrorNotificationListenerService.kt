package com.openmirror.app

import android.app.Notification
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification

/** Process-wide bridge from the notification listener to the active Companion controller. */
object MirrorNotificationBridge {
    @Volatile var onPosted: ((NotificationCandidate) -> Unit)? = null
    @Volatile var onRemoved: ((String) -> Unit)? = null
}

/** Optional notification access: forwards newly posted notifications through the controller. */
class MirrorNotificationListenerService : NotificationListenerService() {
    override fun onNotificationPosted(sbn: StatusBarNotification) {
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
        val candidate = NotificationCandidate(
            packageName = sbn.packageName,
            key = sbn.key,
            appLabel = appLabel,
            title = title,
            text = text,
            ongoing = (flags and Notification.FLAG_ONGOING_EVENT) != 0,
            foregroundService = (flags and Notification.FLAG_FOREGROUND_SERVICE) != 0,
            groupSummary = (flags and Notification.FLAG_GROUP_SUMMARY) != 0,
        )
        MirrorNotificationBridge.onPosted?.invoke(candidate)
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        MirrorNotificationBridge.onRemoved?.invoke(sbn.key)
    }
}
