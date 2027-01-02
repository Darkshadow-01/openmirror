package com.openmirror.app

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.graphics.drawable.Icon
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Looper
import android.util.DisplayMetrics
import android.view.Display
import android.view.Surface
import com.openmirror.protocol.VideoFeedback
import com.openmirror.protocol.VideoPacket
import com.openmirror.protocol.VideoPacketType
import java.nio.ByteBuffer

/** Process-wide callbacks between the capture service and the connected controller. */
object VideoCaptureBridge {
    @Volatile var onPacket: ((VideoPacket) -> Unit)? = null
    @Volatile var onError: ((String) -> Unit)? = null
    @Volatile var onFeedback: ((VideoFeedback) -> Unit)? = null
    @Volatile var onEndSession: (() -> Unit)? = null
}

// Foreground host for MediaProjection + MediaCodec H.264 screen capture.
class MirrorForegroundService : Service() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val encoderLock = Any()
    private var projection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null
    @Volatile
    private var encoder: MediaCodec? = null
    private var encoderThread: HandlerThread? = null
    private var encoderHandler: Handler? = null
    private var displayManager: DisplayManager? = null
    private var inputSurface: Surface? = null
    @Volatile
    private var stopped = false
    private var sequence = 0L
    private var configSent = false
    @Volatile
    private var activeGeometry: CaptureGeometry? = null
    private var densityDpi = DisplayMetrics.DENSITY_DEFAULT
    private val bitrateController = AdaptiveBitrateController()

    override fun onCreate() {
        super.onCreate()
        displayManager = getSystemService(DisplayManager::class.java)
        VideoCaptureBridge.onFeedback = { feedback -> handleFeedback(feedback) }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_END_SESSION) {
            VideoCaptureBridge.onEndSession?.invoke()
            requestStop(null)
            return START_NOT_STICKY
        }
        if (intent == null) {
            requestStop(null)
            return START_NOT_STICKY
        }
        createNotificationChannel()
        startForegroundWithNotification()
        if (projection != null || encoder != null) {
            return START_NOT_STICKY
        }
        stopped = false
        startCapture(intent)
        return START_NOT_STICKY
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        checkDisplayGeometry()
    }

    override fun onDestroy() {
        if (VideoCaptureBridge.onFeedback != null) {
            VideoCaptureBridge.onFeedback = null
        }
        if (!stopped) {
            stopped = true
            cleanup()
        }
        super.onDestroy()
    }

    private fun startForegroundWithNotification() {
        val notification = buildNotification()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun startCapture(intent: Intent) {
        try {
            val resultCode = intent.getIntExtra(EXTRA_RESULT_CODE, Activity.RESULT_CANCELED)
            val resultData = if (Build.VERSION.SDK_INT >= 33) {
                intent.getParcelableExtra(EXTRA_RESULT_DATA, Intent::class.java)
            } else {
                @Suppress("DEPRECATION")
                intent.getParcelableExtra(EXTRA_RESULT_DATA)
            }
            if (resultCode != Activity.RESULT_OK || resultData == null) {
                requestStop("Screen capture permission was denied.")
                return
            }
            val manager = getSystemService(MediaProjectionManager::class.java)
            val mediaProjection = manager?.getMediaProjection(resultCode, resultData)
            if (mediaProjection == null) {
                requestStop("Screen capture could not start.")
                return
            }
            projection = mediaProjection
            mediaProjection.registerCallback(projectionCallback, mainHandler)

            densityDpi = resources.displayMetrics.densityDpi
            val geometry = currentDisplayGeometry()
            if (geometry == null) {
                requestStop("Screen capture display is unavailable.")
                return
            }
            val thread = HandlerThread("openmirror-video").also { it.start() }
            encoderThread = thread
            encoderHandler = Handler(thread.looper)
            displayManager?.registerDisplayListener(displayListener, mainHandler)
            startEncoder(geometry)
        } catch (e: Exception) {
            requestStop("Screen capture failed: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun currentDisplayGeometry(): CaptureGeometry? {
        val display = displayManager?.getDisplay(Display.DEFAULT_DISPLAY) ?: return null
        val metrics = DisplayMetrics()
        @Suppress("DEPRECATION")
        display.getRealMetrics(metrics)
        if (metrics.widthPixels <= 0 || metrics.heightPixels <= 0) return null
        return captureGeometry(metrics.widthPixels, metrics.heightPixels, display.rotation)
    }

    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit

        override fun onDisplayRemoved(displayId: Int) = Unit

        override fun onDisplayChanged(displayId: Int) {
            if (displayId == Display.DEFAULT_DISPLAY) checkDisplayGeometry()
        }
    }

    private fun checkDisplayGeometry() {
        if (stopped || projection == null) return
        val geometry = currentDisplayGeometry() ?: return
        val handler = encoderHandler ?: return
        handler.post {
            if (stopped || !needsEncoderReconfigure(activeGeometry, geometry)) return@post
            try {
                synchronized(encoderLock) {
                    stopEncoderLocked()
                    startEncoderLocked(geometry)
                }
            } catch (e: Exception) {
                requestStop("Video encoder reconfigure failed: ${e.message ?: e.javaClass.simpleName}")
            }
        }
    }

    private fun handleFeedback(feedback: VideoFeedback) {
        val handler = encoderHandler ?: return
        if (stopped) return
        handler.post {
            if (stopped) return@post
            val decision = bitrateController.onFeedback(feedback)
            synchronized(encoderLock) {
                val codec = encoder ?: return@synchronized
                val params = Bundle().apply {
                    putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, decision.bitrateBps)
                    if (decision.requestKeyframe) {
                        putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
                    }
                }
                runCatching { codec.setParameters(params) }
            }
        }
    }

    private fun startEncoder(geometry: CaptureGeometry) {
        synchronized(encoderLock) {
            stopEncoderLocked()
            startEncoderLocked(geometry)
        }
    }

    private fun startEncoderLocked(geometry: CaptureGeometry) {
        val width = geometry.encodeWidth
        val height = geometry.encodeHeight
        val handler = encoderHandler ?: error("encoder handler missing")
        val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        val encoderCaps = runCatching {
            codec.codecInfo.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC)
                .encoderCapabilities
        }.getOrNull()
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(
                MediaFormat.KEY_COLOR_FORMAT,
                MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface,
            )
            setInteger(MediaFormat.KEY_BIT_RATE, bitrateController.bitrateBps)
            setInteger(MediaFormat.KEY_FRAME_RATE, ENCODE_FRAME_RATE)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, ENCODE_I_FRAME_INTERVAL_SECONDS)
            setInteger(MediaFormat.KEY_PROFILE, MediaCodecInfo.CodecProfileLevel.AVCProfileBaseline)
            setInteger(MediaFormat.KEY_PRIORITY, 0)
            if (encoderCaps?.isBitrateModeSupported(
                    MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR,
                ) == true
            ) {
                setInteger(
                    MediaFormat.KEY_BITRATE_MODE,
                    MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR,
                )
            }
        }
        codec.setCallback(encoderCallback, handler)
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        val surface = codec.createInputSurface()
        activeGeometry = geometry
        configSent = false
        encoder = codec
        inputSurface = surface
        codec.start()
        requestSyncFrame(codec)

        val display = projection?.createVirtualDisplay(
            "OpenMirror",
            width,
            height,
            densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
            surface,
            null,
            handler,
        )
        if (display == null) {
            error("Screen capture display could not start.")
        }
        virtualDisplay = display
        requestSyncFrame(codec)
    }

    private fun stopEncoderLocked() {
        val codec = encoder
        encoder = null
        activeGeometry = null
        configSent = false
        if (codec != null) {
            runCatching { codec.stop() }
            runCatching { codec.release() }
        }
        inputSurface?.let { runCatching { it.release() } }
        inputSurface = null
        virtualDisplay?.let { runCatching { it.release() } }
        virtualDisplay = null
    }

    private fun requestSyncFrame(codec: MediaCodec) {
        runCatching {
            val params = Bundle().apply {
                putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
            }
            codec.setParameters(params)
        }
    }

    private val projectionCallback = object : MediaProjection.Callback() {
        override fun onStop() {
            if (!stopped) requestStop("Screen capture stopped.")
        }
    }

    private val encoderCallback = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) = Unit

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
            if (stopped || codec !== encoder) return
            configSent = false
            val csd0 = format.getByteBuffer("csd-0")?.let { bufferToBytes(it) }
            val csd1 = format.getByteBuffer("csd-1")?.let { bufferToBytes(it) }
            emitConfig(csd0, csd1)
        }

        override fun onOutputBufferAvailable(
            codec: MediaCodec,
            index: Int,
            info: MediaCodec.BufferInfo,
        ) {
            if (stopped || codec !== encoder) {
                runCatching { codec.releaseOutputBuffer(index, false) }
                return
            }
            try {
                val isConfig = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
                if (isConfig) {
                    if (!configSent) {
                        val buffer = codec.getOutputBuffer(index)
                        if (buffer != null && info.size > 0) {
                            emitConfig(bufferToBytes(buffer, info.offset, info.size), null)
                        }
                    }
                } else if (info.size > 0) {
                    val buffer = codec.getOutputBuffer(index)
                    if (buffer != null) {
                        val annexB = normalizeAnnexB(
                            bufferToBytes(buffer, info.offset, info.size),
                        )
                        if (annexB.isNotEmpty()) {
                            val geometry = activeGeometry ?: return
                            val keyframe = (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0 ||
                                containsIdrFrame(annexB)
                            sequence += 1
                            val timestampUs = if (info.presentationTimeUs > 0) {
                                info.presentationTimeUs
                            } else {
                                System.nanoTime() / 1000
                            }
                            val packet = VideoPacket(
                                type = VideoPacketType.FRAME,
                                keyframe = keyframe,
                                rotationQuarterTurns = geometry.rotationQuarterTurns,
                                width = geometry.encodeWidth,
                                height = geometry.encodeHeight,
                                sequence = sequence,
                                timestampUs = timestampUs,
                                data = annexB,
                            )
                            VideoCaptureBridge.onPacket?.invoke(packet)
                        }
                    }
                }
            } catch (_: Exception) {
                // Ignore a malformed output buffer; the next frame can still flow.
            } finally {
                runCatching { codec.releaseOutputBuffer(index, false) }
            }
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
            if (codec === encoder) {
                requestStop("Video encoder error (${e.errorCode}): ${e.message ?: "unknown"}")
            }
        }
    }

    private fun emitConfig(csd0: ByteArray?, csd1: ByteArray?) {
        val geometry = activeGeometry ?: return
        val config = mergeCodecConfig(csd0, csd1)
        if (config.isEmpty()) return
        configSent = true
        val packet = VideoPacket(
            type = VideoPacketType.CONFIG,
            keyframe = false,
            rotationQuarterTurns = geometry.rotationQuarterTurns,
            width = geometry.encodeWidth,
            height = geometry.encodeHeight,
            sequence = sequence,
            timestampUs = 0,
            data = config,
        )
        VideoCaptureBridge.onPacket?.invoke(packet)
    }

    private fun bufferToBytes(
        buffer: ByteBuffer,
        offset: Int = buffer.position(),
        size: Int = buffer.remaining(),
    ): ByteArray {
        val duplicate = buffer.duplicate()
        val bytes = ByteArray(size)
        duplicate.position(offset)
        duplicate.get(bytes, 0, size)
        return bytes
    }

    private fun requestStop(error: String?) {
        mainHandler.post {
            if (stopped) return@post
            stopped = true
            cleanup()
            if (error != null) VideoCaptureBridge.onError?.invoke(error)
            stopSelf()
        }
    }

    private fun cleanup() {
        displayManager?.unregisterDisplayListener(displayListener)
        synchronized(encoderLock) { stopEncoderLocked() }
        val activeProjection = projection
        projection = null
        if (activeProjection != null) {
            runCatching { activeProjection.unregisterCallback(projectionCallback) }
            runCatching { activeProjection.stop() }
        }
        encoderHandler = null
        encoderThread?.let { runCatching { it.quitSafely() } }
        encoderThread = null
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
    }

    private fun createNotificationChannel() {
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Screen sharing",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = "Shown while OpenMirror shares your phone screen."
        }
        getSystemService(NotificationManager::class.java)?.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val openApp = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val endSession = PendingIntent.getService(
            this,
            1,
            Intent(this, MirrorForegroundService::class.java).setAction(ACTION_END_SESSION),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_check)
            .setContentTitle("Mirroring screen")
            .setContentText("OpenMirror is sharing your screen with your desktop.")
            .setOngoing(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setContentIntent(openApp)
            .addAction(
                Notification.Action.Builder(
                    Icon.createWithResource(this, R.drawable.ic_stop),
                    "End session",
                    endSession,
                ).build(),
            )
            .build()
    }

    companion object {
        const val ACTION_END_SESSION = "com.openmirror.app.action.END_SESSION"
        const val EXTRA_RESULT_CODE = "openmirror.media_projection.result_code"
        const val EXTRA_RESULT_DATA = "openmirror.media_projection.result_data"
        private const val CHANNEL_ID = "openmirror_mirroring"
        private const val NOTIFICATION_ID = 4201
    }
}
