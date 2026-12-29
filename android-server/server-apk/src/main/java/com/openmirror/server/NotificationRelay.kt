package com.openmirror.server

import android.app.Notification
import android.app.RemoteInput
import android.content.Intent
import android.os.Bundle
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import java.util.concurrent.ConcurrentHashMap

/**
 * Phase 2e notification mirroring + quick reply (PHASE_2 §3, stream 5).
 *
 * Mirrored notifications are RAM-only (pending map is volatile, never
 * persisted). The desktop only receives them while the LAN session is trusted
 * ([QuicLanServer.sendNotification] gates on authorization). Quick replies
 * arrive as `NotificationReply` frames (0x08) and are injected back into the
 * original notification's RemoteInput action.
 *
 * Requires the user to enable notification access in system settings.
 */
class NotificationRelay : NotificationListenerService() {

    private val pending = ConcurrentHashMap<Long, StatusBarNotification>()

    override fun onListenerConnected() {
        instance = this
        Log.i(TAG, "notification listener connected")
    }

    override fun onListenerDisconnected() {
        if (instance === this) instance = null
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        if (sbn.packageName == packageName) return
        val callback = onNotification ?: return
        val n = sbn.notification
        val appName = appLabel(sbn.packageName)
        val title = n.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        val body = n.extras.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty()
        val supportsQuickReply = n.actions?.any { action ->
            action.remoteInputs?.any { it.allowFreeFormInput } == true
        } == true
        val id = wireId(sbn)
        val message = NotificationMessage(
            id = id,
            appName = clip(appName, NOTIFICATION_APP_NAME_MAX_BYTES),
            title = clip(title, NOTIFICATION_TITLE_MAX_BYTES),
            body = clip(body, NOTIFICATION_BODY_MAX_BYTES),
            timestampMs = sbn.postTime,
            supportsQuickReply = supportsQuickReply,
            icon = null,
        )
        if (encodeNotification(message) == null) return
        pending[id] = sbn
        callback(message)
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        pending.remove(wireId(sbn))
    }

    private fun reply(notificationId: Long, text: String): Boolean {
        val bytes = text.toByteArray(Charsets.UTF_8).size
        if (bytes !in 1..QUICK_REPLY_TEXT_MAX_BYTES) return false
        val sbn = pending[notificationId] ?: return false
        val action = sbn.notification.actions?.firstOrNull { candidate ->
            candidate.remoteInputs?.any { it.allowFreeFormInput } == true
        } ?: return false
        val input = action.remoteInputs?.firstOrNull { it.allowFreeFormInput } ?: return false
        val intent = Intent()
        val results = Bundle().apply { putCharSequence(input.resultKey, text) }
        @Suppress("DEPRECATION")
        RemoteInput.addResultsToIntent(arrayOf(input), intent, results)
        return try {
            @Suppress("DEPRECATION")
            action.actionIntent.send(this, 0, intent)
            true
        } catch (e: Exception) {
            Log.w(TAG, "quick reply send failed: ${e.javaClass.simpleName}")
            false
        }
    }

    private fun appLabel(pkg: String): String = try {
        val info = packageManager.getApplicationInfo(pkg, 0)
        packageManager.getApplicationLabel(info).toString().ifEmpty { pkg }
    } catch (_: Exception) {
        pkg
    }

    private fun clip(text: String, maxBytes: Int): String {
        if (text.toByteArray(Charsets.UTF_8).size <= maxBytes) return text
        val out = StringBuilder()
        var used = 0
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            val piece = String(Character.toChars(cp))
            val n = piece.toByteArray(Charsets.UTF_8).size
            if (used + n > maxBytes) break
            out.append(piece)
            used += n
            i += Character.charCount(cp)
        }
        return out.toString()
    }

    companion object {
        private const val TAG = "OpenMirrorNotif"

        @Volatile
        internal var onNotification: ((NotificationMessage) -> Unit)? = null

        @Volatile
        private var instance: NotificationRelay? = null

        private fun wireId(sbn: StatusBarNotification): Long =
            (sbn.packageName.hashCode().toLong() shl 32) xor (sbn.id.toLong() and 0xffffffffL)

        /** Inject a desktop quick reply into the matching mirrored notification. */
        fun replyTo(notificationId: Long, text: String): Boolean =
            instance?.reply(notificationId, text) ?: false
    }
}
