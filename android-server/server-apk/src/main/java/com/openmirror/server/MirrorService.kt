package com.openmirror.server

import android.app.Application
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.media.projection.MediaProjectionManager
import android.os.IBinder
import android.util.Log

/**
 * Foreground service that owns the capture → encode → stream pipeline.
 * Receives the MediaProjection consent token from PermissionActivity.
 */
class MirrorService : Service() {

    private var encoder: H264Encoder? = null
    private var capture: ScreenCapture? = null
    private var socket: SocketServer? = null

    override fun onCreate() {
        super.onCreate()
        Log.i(TAG, "onCreate")
        createNotificationChannel()
        startForeground(NOTIFICATION_ID, buildNotification())
        Log.i(TAG, "onCreate: foreground started")
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        Log.i(TAG, "onStartCommand: extras=${intent?.extras}")
        val resultCode = intent?.getIntExtra(EXTRA_RESULT_CODE, -999) ?: -999
        val data = intent?.getParcelableExtra(EXTRA_RESULT_DATA) as? Intent

        if (resultCode == -999 || data == null) {
            Log.w(TAG, "onStartCommand: no permission data, stopping")
            stopSelf()
            return START_NOT_STICKY
        }

        Log.i(TAG, "onStartCommand: starting pipeline")
        val mpm = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val mediaProjection = mpm.getMediaProjection(resultCode, data)

        val displayMetrics = resources.displayMetrics
        val width = displayMetrics.widthPixels
        val height = displayMetrics.heightPixels

        val enc = H264Encoder(width, height)
        val sock = SocketServer(port = 7100)
        val cap = ScreenCapture(application as Application, mediaProjection, enc)

        enc.onEncodedFrame = { seq, ts, w, h, keyframe, data ->
            sock.sendFrame(seq, ts, w, h, keyframe, data)
        }
        enc.onEncoderError = { e ->
            android.util.Log.e(TAG, "encoder error", e)
        }
        sock.onError = { e ->
            android.util.Log.e(TAG, "socket error", e)
            stopSelf()
        }
        sock.onConnected = {
            android.util.Log.i(TAG, "desktop connected")
        }
        sock.onDisconnected = {
            android.util.Log.i(TAG, "desktop disconnected")
            stopSelf()
        }

        sock.start()
        enc.start()
        cap.start()

        encoder = enc
        socket = sock
        capture = cap

        return START_STICKY
    }

    override fun onDestroy() {
        capture?.stop()
        encoder?.stop()
        socket?.stop()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun createNotificationChannel() {
        val channel = NotificationChannel(
            CHANNEL_ID, "OpenMirror Mirroring",
            NotificationManager.IMPORTANCE_LOW,
        )
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        return Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("OpenMirror")
            .setContentText("Screen mirroring active")
            .setSmallIcon(android.R.drawable.ic_menu_share)
            .setOngoing(true)
            .build()
    }

    companion object {
        private const val TAG = "OpenMirrorService"
        private const val CHANNEL_ID = "openmirror_mirroring"
        private const val NOTIFICATION_ID = 1
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_RESULT_DATA = "result_data"
    }
}
