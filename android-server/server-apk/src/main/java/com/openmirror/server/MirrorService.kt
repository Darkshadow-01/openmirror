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
    private var sasFingerprint: String? = null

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

        Log.i(TAG, "onStartCommand: resultCode=$resultCode, data=${data != null}")

        if (resultCode == -999 || data == null) {
            Log.w(TAG, "onStartCommand: no permission data, stopping")
            stopSelf()
            return START_NOT_STICKY
        }

        Log.i(TAG, "onStartCommand: starting pipeline")
        val mpm = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val mediaProjection = mpm.getMediaProjection(resultCode, data)
        Log.i(TAG, "onStartCommand: mediaProjection=${mediaProjection != null}")

        // Use display metrics passed from PermissionActivity (Activity context)
        // instead of getRealMetrics in Service context (unreliable on newer Android)
        val width = intent.getIntExtra(EXTRA_WIDTH, 1080).let { if (it % 2 != 0) it - 1 else it }
        val height = intent.getIntExtra(EXTRA_HEIGHT, 2400).let { if (it % 2 != 0) it - 1 else it }
        val densityDpi = intent.getIntExtra(EXTRA_DENSITY, 320)
        Log.i(TAG, "onStartCommand: display ${width}x${height} dpi=$densityDpi (from Activity)")

        val enc = H264Encoder(width, height)
        val sock = SocketServer(port = 7100)
        val cap = ScreenCapture(application as Application, mediaProjection, enc, width, height, densityDpi)

        enc.onEncodedFrame = { seq, ts, w, h, keyframe, data ->
            Log.d(TAG, "onEncodedFrame: seq=$seq, ts=$ts, ${w}x${h}, keyframe=$keyframe, size=${data.size}")
            sock.sendFrame(seq, ts, w, h, keyframe, data)
        }
        enc.onEncoderError = { e ->
            Log.e(TAG, "encoder error", e)
        }
        sock.onError = { e ->
            Log.e(TAG, "socket error", e)
        }
        sock.onConnected = { fingerprint ->
            Log.i(TAG, "desktop connected, requesting keyframe")
            sasFingerprint = fingerprint
            updateNotificationWithSAS(fingerprint)
            enc.requestKeyFrame()
        }
        sock.onDisconnected = {
            Log.i(TAG, "desktop disconnected, waiting for reconnection")
            enc.requestKeyFrame()
        }

        Log.i(TAG, "onStartCommand: starting SocketServer")
        sock.start()
        Log.i(TAG, "onStartCommand: SocketServer started, starting encoder")
        enc.start()
        Log.i(TAG, "onStartCommand: encoder started, starting capture")
        cap.start()
        Log.i(TAG, "onStartCommand: all components started")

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
    
    private fun updateNotificationWithSAS(fingerprint: String?) {
        val nm = getSystemService(NotificationManager::class.java)
        val notification = Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("OpenMirror - Encrypted")
            .setContentText("SAS: ${fingerprint ?: "Verifying..."}")
            .setSmallIcon(android.R.drawable.ic_lock_lock)
            .setOngoing(true)
            .build()
        nm.notify(NOTIFICATION_ID, notification)
    }

    companion object {
        private const val TAG = "OpenMirrorService"
        private const val CHANNEL_ID = "openmirror_mirroring"
        private const val NOTIFICATION_ID = 1
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_RESULT_DATA = "result_data"
        const val EXTRA_WIDTH = "display_width"
        const val EXTRA_HEIGHT = "display_height"
        const val EXTRA_DENSITY = "display_density"
    }
}
