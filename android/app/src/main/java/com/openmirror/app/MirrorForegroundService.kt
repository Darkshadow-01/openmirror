package com.openmirror.app

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Looper
import android.view.Surface
import com.openmirror.protocol.VideoPacket
import com.openmirror.protocol.VideoPacketType
import java.nio.ByteBuffer

/** Process-wide callbacks from the capture service to the connected controller. */
object VideoCaptureBridge {
    @Volatile var onPacket: ((VideoPacket) -> Unit)? = null
    @Volatile var onError: ((String) -> Unit)? = null
}

// Foreground host for MediaProjection + MediaCodec H.264 screen capture.
class MirrorForegroundService : Service() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var projection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null
    private var encoder: MediaCodec? = null
    private var encoderThread: HandlerThread? = null
    private var inputSurface: Surface? = null
    @Volatile
    private var stopped = false
    private var sequence = 0L
    private var configSent = false
    @Volatile
    private var encodeWidth = 0
    @Volatile
    private var encodeHeight = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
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

    override fun onDestroy() {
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

            val metrics = resources.displayMetrics
            val (width, height) = fitEncodeSize(metrics.widthPixels, metrics.heightPixels)
            encodeWidth = width
            encodeHeight = height
            val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
                setInteger(
                    MediaFormat.KEY_COLOR_FORMAT,
                    MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface,
                )
                setInteger(MediaFormat.KEY_BIT_RATE, ENCODE_BIT_RATE)
                setInteger(MediaFormat.KEY_FRAME_RATE, ENCODE_FRAME_RATE)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, ENCODE_I_FRAME_INTERVAL_SECONDS)
                setInteger(MediaFormat.KEY_PROFILE, MediaCodecInfo.CodecProfileLevel.AVCProfileBaseline)
            }

            val thread = HandlerThread("openmirror-video").also { it.start() }
            encoderThread = thread
            val handler = Handler(thread.looper)
            val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
            encoder = codec
            codec.setCallback(encoderCallback, handler)
            codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val surface = codec.createInputSurface()
            inputSurface = surface
            codec.start()

            val displayManager = getSystemService(DisplayManager::class.java)
            val display = mediaProjection.createVirtualDisplay(
                "OpenMirror",
                width,
                height,
                metrics.densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                surface,
                null,
                handler,
            )
            if (display == null) {
                requestStop("Screen capture display could not start.")
                return
            }
            virtualDisplay = display
        } catch (e: Exception) {
            requestStop("Screen capture failed: ${e.message ?: e.javaClass.simpleName}")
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
            if (stopped) return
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
            if (stopped) {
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
                                rotationQuarterTurns = 0,
                                width = encodeWidth,
                                height = encodeHeight,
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
            requestStop("Video encoder error (${e.errorCode}): ${e.message ?: "unknown"}")
        }
    }

    private fun emitConfig(csd0: ByteArray?, csd1: ByteArray?) {
        val config = mergeCodecConfig(csd0, csd1)
        if (config.isEmpty()) return
        configSent = true
        val packet = VideoPacket(
            type = VideoPacketType.CONFIG,
            keyframe = false,
            rotationQuarterTurns = 0,
            width = encodeWidth,
            height = encodeHeight,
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
        val codec = encoder
        encoder = null
        if (codec != null) {
            runCatching { codec.stop() }
            runCatching { codec.release() }
        }
        inputSurface?.let { runCatching { it.release() } }
        inputSurface = null
        virtualDisplay?.let { runCatching { it.release() } }
        virtualDisplay = null
        val activeProjection = projection
        projection = null
        if (activeProjection != null) {
            runCatching { activeProjection.unregisterCallback(projectionCallback) }
            runCatching { activeProjection.stop() }
        }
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
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_check)
            .setContentTitle("Mirroring screen")
            .setContentText("OpenMirror is sharing your screen with your desktop.")
            .setOngoing(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setContentIntent(openApp)
            .build()
    }

    companion object {
        const val EXTRA_RESULT_CODE = "openmirror.media_projection.result_code"
        const val EXTRA_RESULT_DATA = "openmirror.media_projection.result_data"
        private const val CHANNEL_ID = "openmirror_mirroring"
        private const val NOTIFICATION_ID = 4201
    }
}
