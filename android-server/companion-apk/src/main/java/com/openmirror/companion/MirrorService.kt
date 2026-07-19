package com.openmirror.companion

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.util.DisplayMetrics
import android.util.Log
import android.view.WindowManager

class MirrorService : Service() {
    private var quicServer: MirrorQuicServer? = null
    private var mdnsAdvertiser: MdnsAdvertiser? = null
    private var encoder: H264Encoder? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createNotificationChannel()
        startForeground(NOTIFICATION_ID, createNotification())
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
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

        quicServer = MirrorQuicServer(port)
        quicServer?.onBitrateHint = { bitrateBps ->
            encoder?.updateBitrate(bitrateBps)
        }
        quicServer?.start()

        mdnsAdvertiser = MdnsAdvertiser(this)
        mdnsAdvertiser?.advertise(port)

        // Get screen resolution for encoder
        val wm = getSystemService(WINDOW_SERVICE) as WindowManager
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        wm.defaultDisplay.getRealMetrics(metrics)
        val screenW = metrics.widthPixels
        val screenH = metrics.heightPixels

        // Scale down to 720p max while preserving device aspect ratio.
        // H.264 requires even dimensions — round to nearest even number.
        val maxDim = 1280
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

        Log.i(TAG, "Mirror service started on port $port, encoder ${encW}x${encH}")
    }

    override fun onDestroy() {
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

    private fun createNotification(): Notification {
        return Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("OpenMirror")
            .setContentText("Mirroring your screen")
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setOngoing(true)
            .build()
    }

    companion object {
        private const val TAG = "MirrorService"
        private const val CHANNEL_ID = "mirror_channel"
        private const val NOTIFICATION_ID = 1
    }
}
