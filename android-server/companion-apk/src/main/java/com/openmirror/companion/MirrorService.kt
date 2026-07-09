package com.openmirror.companion

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.util.Log
import java.net.InetSocketAddress

class MirrorService : Service() {
    private var quicServer: QuicServer? = null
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

        // Start QUIC server
        quicServer = QuicServer(port)
        quicServer?.start()

        // Start mDNS advertisement
        mdnsAdvertiser = MdnsAdvertiser(this)
        mdnsAdvertiser?.advertise(port)

        // Start H.264 encoding + streaming
        encoder = H264Encoder(this, resultCode, data) { frame ->
            quicServer?.sendVideoFrame(frame)
        }
        encoder?.start()

        Log.i(TAG, "Mirror service started on port $port")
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
