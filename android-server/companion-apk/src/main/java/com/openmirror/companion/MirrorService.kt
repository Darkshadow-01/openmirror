package com.openmirror.companion

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.IBinder
import android.util.DisplayMetrics
import android.util.Log
import android.view.WindowManager

class MirrorService : Service() {
    private var quicServer: MirrorQuicServer? = null
    private var mdnsAdvertiser: MdnsAdvertiser? = null
    private var encoder: H264Encoder? = null
    private var notificationManager: NotificationManager? = null

    // P1b: true while the connected desktop is unverified — shows the
    // notification "Trust" action (explicit SAS confirmation).
    @Volatile private var pendingTrust: Boolean = false

    // G1: "in use by <name>" — the desktop's display name, shown only while
    // the peer is trusted (MirrorQuicServer fires onSessionInfo post-TOFU only).
    private var peerName: String? = null

    // Notification action receiver: pins the current desktop after user confirmation.
    private val trustReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            val server = quicServer ?: return
            if (server.trustCurrentDesktop()) {
                pendingTrust = false
                // G1: the flush inside trustCurrentDesktop already set
                // peerName — re-notify so the final notification carries
                // "In use by <name>" (G1⑪: canonical phrase, verbatim in
                // both APKs — server-apk's title uses the same words).
                updateNotification(
                    if (peerName != null) "In use by $peerName"
                    else "Connected — desktop trusted"
                )
            }
        }
    }

    // G1④: register/unregister strictly paired. Without this flag a service
    // restart path that re-enters registration before onDestroy would
    // double-register (duplicate Trust delivery) or unregister twice
    // (IllegalArgumentException).
    private var trustReceiverRegistered = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        notificationManager = getSystemService(NotificationManager::class.java)
        createNotificationChannel()
        startForeground(NOTIFICATION_ID, createNotification("Preparing..."))
        // P1b: listen for the explicit "Trust" confirmation action. F1
        // (appsec 🔴, mirrored from server-apk): pre-API 33 has no
        // RECEIVER_NOT_EXPORTED, so there the trust action is gated on a
        // signature permission — any other app's TRUST_DESKTOP broadcast is
        // dropped at delivery instead of pinning itself as trusted.
        if (!trustReceiverRegistered) {
            val filter = IntentFilter(ACTION_TRUST_DESKTOP)
            if (Build.VERSION.SDK_INT >= 33) {
                registerReceiver(trustReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
            } else {
                registerReceiver(trustReceiver, filter, TRUST_PERMISSION, null)
            }
            trustReceiverRegistered = true
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }

        val resultCode = intent?.getIntExtra("resultCode", 0) ?: 0
        @Suppress("DEPRECATION")
        val data = intent?.getParcelableExtra<Intent>("data")

        if (resultCode == 0 || data == null) {
            stopSelf()
            return START_NOT_STICKY
        }

        startMirror(resultCode, data)
        return START_STICKY
    }

    private fun startMirror(resultCode: Int, data: Intent) {
        val port = 7200

        // Read settings from SharedPreferences
        val settings = getSharedPreferences("openmirror_settings", MODE_PRIVATE)
        val nickname = settings.getString("nickname", "") ?: ""
        val resolutionIndex = settings.getInt("resolution_index", 0)
        val bitrateMbps = settings.getInt("bitrate_mbps", 10)

        quicServer = MirrorQuicServer(port, this)
        quicServer?.onBitrateHint = { bitrateBps ->
            // Apply bitrate cap from settings
            val capBps = bitrateMbps * 1_000_000
            val cappedBps = bitrateBps.coerceAtMost(capBps)
            encoder?.updateBitrate(cappedBps)
        }
        quicServer?.onConnected = { sas, trusted ->
            pendingTrust = !trusted
            val status = if (trusted) {
                "Connected — desktop trusted"
            } else {
                "SAS: ${sas ?: "..."} — compare on desktop, then tap Trust"
            }
            updateNotification(status)
            Log.i(TAG, "QUIC connected, trusted=$trusted")
        }
        quicServer?.onSessionInfo = { name ->
            // G1: post-TOFU only (MirrorQuicServer gates the callback).
            peerName = name
            updateNotification("In use by $name") // G1⑪: canonical phrase
            Log.i(TAG, "desktop display name: $name")
        }
        quicServer?.onDisconnected = {
            pendingTrust = false
            peerName = null
            updateNotification("Disconnected")
        }
        quicServer?.start()

        mdnsAdvertiser = MdnsAdvertiser(this)
        mdnsAdvertiser?.advertise(port, nickname)

        // Get screen resolution for encoder
        val wm = getSystemService(WINDOW_SERVICE) as WindowManager
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        wm.defaultDisplay.getRealMetrics(metrics)
        val screenW = metrics.widthPixels
        val screenH = metrics.heightPixels

        // Resolution setting: 0=Auto, 1=720p, 2=1080p, 3=1440p
        val maxDim = when (resolutionIndex) {
            1 -> 1280   // 720p
            2 -> 1920   // 1080p
            3 -> 2560   // 1440p
            else -> 1280 // Auto = 720p (safe default)
        }

        // Scale down while preserving device aspect ratio.
        // H.264 requires even dimensions — round to nearest even number.
        val (encW, encH) = if (screenW > screenH) {
            val scale = maxDim.toFloat() / screenW
            Pair(maxDim, ((screenH * scale).toInt() / 2) * 2)
        } else {
            val scale = maxDim.toFloat() / screenH
            Pair(((screenW * scale).toInt() / 2) * 2, maxDim)
        }

        encoder = H264Encoder(
            context = this,
            resultCode = resultCode,
            data = data,
            onFrame = { frame, width, height, isKeyframe, timestampUs ->
                quicServer?.sendVideoFrame(frame, width, height, isKeyframe, timestampUs)
            },
            width = encW,
            height = encH,
        )
        encoder?.start()

        updateNotification("Mirroring — waiting for connection")
        Log.i(TAG, "Mirror service started on port $port, encoder ${encW}x${encH}")
    }

    private fun updateNotification(text: String) {
        notificationManager?.notify(NOTIFICATION_ID, createNotification(text))
    }

    override fun onDestroy() {
        if (trustReceiverRegistered) {
            try { unregisterReceiver(trustReceiver) } catch (_: IllegalArgumentException) {}
            trustReceiverRegistered = false
        }
        encoder?.stop()
        quicServer?.stop()
        mdnsAdvertiser?.unadvertise()
        super.onDestroy()
    }

    private fun createNotificationChannel() {
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Screen Mirroring",
            NotificationManager.IMPORTANCE_LOW
        ).apply {
            description = "Mirroring your screen"
        }
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(channel)
    }

    private fun createNotification(text: String): Notification {
        val stopIntent = Intent(this, MirrorService::class.java).apply {
            action = ACTION_STOP
        }
        val stopPendingIntent = PendingIntent.getService(
            this, 0, stopIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val builder = Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("OpenMirror")
            .setContentText(text)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setOngoing(true)
            .addAction(
                Notification.Action.Builder(
                    null, "Stop", stopPendingIntent
                ).build()
            )
        // P1b: explicit-trust action — only while the connected desktop is
        // unverified (control dispatch is refused until this is tapped).
        if (pendingTrust) {
            val confirmIntent = PendingIntent.getBroadcast(
                this, 1,
                Intent(ACTION_TRUST_DESKTOP).setPackage(packageName),
                PendingIntent.FLAG_IMMUTABLE,
            )
            builder.addAction(
                Notification.Action.Builder(null, "Trust", confirmIntent).build()
            )
        }
        return builder.build()
    }

    companion object {
        private const val TAG = "MirrorService"
        private const val CHANNEL_ID = "mirror_channel"
        private const val NOTIFICATION_ID = 1
        private const val ACTION_STOP = "com.openmirror.companion.STOP"
        // P1b: explicit confirmation action — pins the current handshake peer.
        private const val ACTION_TRUST_DESKTOP = "com.openmirror.companion.TRUST_DESKTOP"
        // F1 (appsec 🔴): signature permission gating the pre-API 33 trust
        // receiver — must match the manifest <permission> name exactly.
        private const val TRUST_PERMISSION = "com.openmirror.companion.permission.TRUST"
    }
}
