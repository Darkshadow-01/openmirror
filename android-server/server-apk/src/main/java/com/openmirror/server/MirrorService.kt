package com.openmirror.server

import android.app.Application
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import java.io.File

/**
 * Foreground service that owns the capture → encode → stream pipeline.
 * Receives the MediaProjection consent token from PermissionActivity.
 */
class MirrorService : Service() {

    private var encoder: H264Encoder? = null
    private var lanEncoder: H264Encoder? = null
    private var capture: ScreenCapture? = null
    private var socket: SocketServer? = null
    // Phase 2e LAN runtime (API 28+): QUIC server + mDNS + audio capture.
    // X25519 (app-layer handshake) and kwik's ChaCha20 fallback both need API 28.
    @Volatile private var lan: QuicLanServer? = null
    private var advertiser: MdnsAdvertiser? = null
    private var audio: AudioStreamer? = null
    // G1: written on the socket thread (onConnected/onSessionInfo/
    // onDisconnected), read on the main thread (trustReceiver) — volatile.
    @Volatile private var sasFingerprint: String? = null
    // G1: "in use by <name>" — the desktop's display name, shown only while
    // the peer is trusted (SocketServer fires onSessionInfo post-TOFU only).
    @Volatile private var desktopTrusted: Boolean = false
    @Volatile private var peerName: String? = null
    @Volatile private var usbConnected = false
    @Volatile private var lanConnected = false
    @Volatile private var destroying = false
    private val mainHandler = Handler(Looper.getMainLooper())
    private val idleStopRunnable = Runnable {
        if (!destroying) {
            Log.i(TAG, "no active mirror session; stopping service")
            stopSelf()
        }
    }

    // Notification action receiver: pins the current desktop after user confirmation.
    private val trustReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == ACTION_STOP_MIRRORING) {
                Log.i(TAG, "stop action requested")
                mainHandler.removeCallbacks(idleStopRunnable)
                stopSelf()
                return
            }
            val sock = socket ?: return
            val usbTrusted = sock.trustCurrentDesktop()
            val lanTrusted = lan?.trustCurrentDesktop() ?: false
            if (usbTrusted || lanTrusted) {
                // The flush inside trustCurrentDesktop fires onSessionInfo
                // while desktopTrusted is still false; flip + re-notify here
                // so the final notification carries "In use by <name>". Do
                // not remove this second notify.
                desktopTrusted = true
                updateNotificationWithSAS(sasFingerprint, trusted = true)
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        Log.i(TAG, "onCreate")
        createNotificationChannel()
        // G1④ + F1: register ONCE per service instance — onStartCommand runs on
        // every (re)start, and re-registering the same receiver double-delivers
        // or throws IllegalArgumentException. Pre-API 33 has no
        // RECEIVER_NOT_EXPORTED, so there the trust action is gated on a
        // signature permission: any other app's TRUST_DESKTOP broadcast is
        // dropped at delivery. (Intent.setPackage on the PendingIntent sender
        // protects nothing on the RECEIVING side — it never did.)
        val filter = IntentFilter(ACTION_TRUST_DESKTOP).apply {
            addAction(ACTION_STOP_MIRRORING)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(trustReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            registerReceiver(trustReceiver, filter, TRUST_PERMISSION, null)
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        Log.i(TAG, "onStartCommand: startId=$startId hasIntent=${intent != null}")
        val resultCode = intent?.getIntExtra(EXTRA_RESULT_CODE, -999) ?: -999
        val data = intent?.getParcelableExtra(EXTRA_RESULT_DATA) as? Intent

        Log.i(TAG, "onStartCommand: resultCode=$resultCode, data=${data != null}")

        if (resultCode == -999 || data == null) {
            Log.w(TAG, "onStartCommand: no permission data, stopping")
            stopSelf()
            return START_NOT_STICKY
        }

        Log.i(TAG, "onStartCommand: starting pipeline")
        // Android 14 requires a running foreground service of type mediaProjection
        // before getMediaProjection (which validates the FGS type inside start()),
        // and consent tokens cannot be reused after a process restart.
        val mediaProjection = try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIFICATION_ID,
                    buildNotification(),
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION,
                )
            } else {
                startForeground(NOTIFICATION_ID, buildNotification())
            }
            Log.i(TAG, "onStartCommand: foreground started")
            val mpm = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            mpm.getMediaProjection(resultCode, data)
        } catch (e: RuntimeException) {
            Log.w(TAG, "onStartCommand: projection start failed: ${e.javaClass.simpleName}: ${e.message}")
            null
        }
        Log.i(TAG, "onStartCommand: mediaProjection=${mediaProjection != null}")
        if (mediaProjection == null) {
            Log.w(TAG, "onStartCommand: no MediaProjection, stopping")
            stopSelf()
            return START_NOT_STICKY
        }

        // Use display metrics passed from PermissionActivity (Activity context)
        // instead of getRealMetrics in Service context (unreliable on newer Android)
        val width = evenDimension(intent.getIntExtra(EXTRA_WIDTH, 1080))
        val height = evenDimension(intent.getIntExtra(EXTRA_HEIGHT, 2400))
        val densityDpi = intent.getIntExtra(EXTRA_DENSITY, 320)
        Log.i(TAG, "onStartCommand: display ${width}x${height} dpi=$densityDpi (from Activity)")

        val videoProfiles = VideoEncoderProbe.probe()
        val videoCapabilities = VideoCapabilities(
            videoProfiles.map { it.toProtocolSupport() }
        )
        Log.i(TAG, "video profiles: ${videoCapabilities.codecs.map { it.codec to "${it.maxWidth}x${it.maxHeight}@${it.maxFps}" }}")
        val usbEnc = H264Encoder(width, height, profiles = videoProfiles)
        val lanEnc = H264Encoder(
            width,
            height,
            bitrateKbps = ABR_START_KBPS,
            profiles = videoProfiles,
        )
        val trustStore = DesktopTrust(DesktopTrust.PrefsTrustStore(this))
        // Ticket #87: audio capture is honest only when both the API and the
        // RECORD_AUDIO grant exist; anything else reports CAPABILITY_AUDIO off.
        val audioAvailable = Build.VERSION.SDK_INT >= 29 &&
            checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        val deviceIdentity = DeviceIdentity(this)
        InjectorBridge.configure(
            intent.getIntExtra(EXTRA_INJECTOR_PORT, -1),
            intent.getStringExtra(EXTRA_INJECTOR_TOKEN),
        )
        val controlSupported = InjectorBridge.isConfigured()
        Log.i(TAG, "control capability available=$controlSupported")
        val sock = SocketServer(
            port = 7100,
            trust = trustStore,
            audioAvailable = audioAvailable,
            videoCapabilities = videoCapabilities,
            deviceFingerprint = deviceIdentity.fingerprintHex(),
            controlSupported = controlSupported,
        )
        val cap = ScreenCapture(
            application as Application,
            mediaProjection,
            listOf(usbEnc, lanEnc),
            width,
            height,
            densityDpi,
        ) {
            // Projection ended externally (system UI) — tear the pipeline down with it.
            stopSelf()
        }
        usbEnc.onSurfaceChanged = { w, h -> cap.updateSurface(usbEnc, w, h) }
        lanEnc.onSurfaceChanged = { w, h -> cap.updateSurface(lanEnc, w, h) }

        usbEnc.onEncodedFrame = { seq, ts, w, h, keyframe, data, codec ->
            Log.d(TAG, "onEncodedFrame: seq=$seq, ts=$ts, ${w}x${h}, keyframe=$keyframe, size=${data.size}")
            sock.sendFrame(seq, ts, w, h, keyframe, data, codec)
        }
        lanEnc.onEncodedFrame = { seq, ts, w, h, keyframe, data, codec ->
            lan?.offerVideo(
                QuicVideoFrame(
                    seq = seq,
                    timestampUs = ts,
                    codec = codec,
                    isKeyframe = keyframe,
                    width = w,
                    height = h,
                    data = data,
                )
            )
        }
        usbEnc.onEncoderError = { e ->
            Log.e(TAG, "encoder error", e)
        }
        lanEnc.onEncoderError = { e ->
            Log.e(TAG, "LAN encoder error", e)
        }
        sock.onError = { e ->
            Log.e(TAG, "socket error", e)
        }
        sock.onConnected = { fingerprint, trusted ->
            Log.i(TAG, "desktop connected (trusted=$trusted), requesting keyframe")
            usbConnected = true
            mainHandler.removeCallbacks(idleStopRunnable)
            sasFingerprint = fingerprint
            desktopTrusted = trusted
            updateNotificationWithSAS(fingerprint, trusted)
            usbEnc.requestKeyFrame()
        }
        sock.onVideoSettings = { settings ->
            // #101: USB settings retune only the USB encoder.
            usbEnc.applyVideoSettings(settings)
        }
        sock.onSessionInfo = { name ->
            // G1: post-TOFU only (SocketServer gates the callback).
            Log.i(TAG, "desktop display name: $name")
            peerName = name
            updateNotificationWithSAS(sasFingerprint, desktopTrusted)
        }
        sock.onDisconnected = {
            Log.i(TAG, "USB desktop disconnected, waiting for reconnection")
            usbConnected = false
            if (!lanConnected) clearActiveDesktop()
            usbEnc.requestKeyFrame()
            scheduleIdleStop()
        }

        Log.i(TAG, "onStartCommand: starting SocketServer")
        sock.start()

        // Phase 2e LAN runtime: QUIC server + mDNS advertisement + audio.
        // LAN is additive to USB; both share the same TOFU pin (SAS flow).
        if (Build.VERSION.SDK_INT >= 28) {
            val lanServer = QuicLanServer(
                port = LAN_PORT,
                trust = trustStore,
                displayName = "Android",
                fileStore = { header -> openIncomingFile(header) },
                videoCapabilities = videoCapabilities,
                controlSupported = controlSupported,
            )
            lanServer.onConnected = { fingerprint, trusted ->
                Log.i(TAG, "LAN desktop connected (trusted=$trusted)")
                lanConnected = true
                mainHandler.removeCallbacks(idleStopRunnable)
                if (trusted) {
                    sasFingerprint = fingerprint
                    desktopTrusted = true
                    updateNotificationWithSAS(fingerprint, true)
                } else if (!desktopTrusted) {
                    sasFingerprint = fingerprint
                    updateNotificationWithSAS(fingerprint, false)
                }
            }
            lanServer.onDisconnected = {
                if (lanConnected) {
                    Log.i(TAG, "LAN desktop disconnected, waiting for reconnection")
                    lanConnected = false
                    if (!usbConnected) clearActiveDesktop()
                    lanEnc.requestKeyFrame()
                    scheduleIdleStop()
                }
            }
            intent.getStringExtra(EXTRA_PAIRING_URI)?.let { uri ->
                if (!lanServer.startQrPairing(uri)) {
                    Log.w(TAG, "LAN QR pairing URI rejected")
                }
            }
            lanServer.onCapabilities = { mask -> Log.i(TAG, "LAN capabilities negotiated: 0x${mask.toString(16)}") }
            // LAN ABR and video settings drive only the dedicated LAN encoder;
            // the USB encoder stays independent so LAN traffic never retunes it.
            lanServer.onBitrateTarget = { kbps -> lanEnc.updateBitrateKbps(kbps) }
            lanServer.onVideoSettings = { settings ->
                lanEnc.applyVideoSettings(settings)
            }
            lanServer.onNotificationReply = { reply ->
                NotificationRelay.replyTo(reply.notificationId, reply.text)
            }
            lanServer.onClipboard = { text -> setDeviceClipboard(text) }
            if (lanServer.start()) {
                lan = lanServer
                NotificationRelay.onNotification = { message -> lanServer.sendNotification(message) }
                val mdns = MdnsAdvertiser(
                    this,
                    LanAdvertisement(
                        fingerprintHex = deviceIdentity.fingerprintHex(),
                        capabilities = androidCapabilities(
                            Build.VERSION.SDK_INT,
                            videoSupported = videoProfiles.isNotEmpty(),
                            controlSupported = controlSupported,
                        ) and trustStore.permissions(),
                    ),
                )
                if (mdns.start()) advertiser = mdns
            }
        }

        // Ticket #87: one Opus capture feeds both transports (USB parity, LAN
        // unchanged). Started even when LAN is unavailable; an init failure
        // flips the USB capability report off instead of streaming silence.
        if (audioAvailable) {
            val streamer = AudioStreamer(
                mediaProjection,
                onUnavailable = { sock.reportAudioUnavailable() },
            ) { seq, timestampUs, opus ->
                val frame = AudioFrame(
                    seq = seq,
                    timestampUs = timestampUs,
                    sampleRateHz = AUDIO_OPUS_SAMPLE_RATE_HZ,
                    channels = 1,
                    opus = opus,
                )
                lan?.sendAudio(frame)
                sock.sendAudio(frame)
            }
            if (streamer.start()) {
                audio = streamer
            } else {
                sock.reportAudioUnavailable()
            }
        }

        // Trust receiver is registered once in onCreate (G1④) — not here.
        Log.i(TAG, "onStartCommand: SocketServer started, starting encoders")
        if (!usbEnc.start()) Log.e(TAG, "USB encoder failed to start")
        if (!lanEnc.start()) Log.e(TAG, "LAN encoder failed to start")
        Log.i(TAG, "onStartCommand: encoders started, starting capture")
        encoder = usbEnc
        lanEncoder = lanEnc
        socket = sock
        capture = cap
        if (!cap.start()) {
            Log.e(TAG, "onStartCommand: capture start failed, stopping")
            stopSelf()
            return START_NOT_STICKY
        }
        Log.i(TAG, "onStartCommand: all components started")

        // A restarted sticky service would receive a stale consent token, which
        // Android 14 rejects; the user reopens the app to grant a new session.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        destroying = true
        mainHandler.removeCallbacks(idleStopRunnable)
        InjectorBridge.close()
        try { unregisterReceiver(trustReceiver) } catch (_: IllegalArgumentException) {}
        NotificationRelay.onNotification = null
        audio?.stop()
        advertiser?.stop()
        lan?.stop()
        lan = null
        advertiser = null
        audio = null
        capture?.stop()
        encoder?.stop()
        lanEncoder?.stop()
        socket?.stop()
        super.onDestroy()
    }

    private fun clearActiveDesktop() {
        peerName = null
        desktopTrusted = false
        sasFingerprint = null
        getSystemService(NotificationManager::class.java)
            .notify(NOTIFICATION_ID, buildNotification())
    }

    private fun scheduleIdleStop() {
        if (destroying) return
        mainHandler.removeCallbacks(idleStopRunnable)
        if (usbConnected || lanConnected) return
        // Session-scoped injector state: closing the loopback link makes the
        // helper drop UHID and restore stay-awake immediately; reconnect on the
        // next control command if a desktop comes back inside the grace window.
        InjectorBridge.resetInputMode()
        InjectorBridge.close()
        Log.i(TAG, "all mirror sessions disconnected; stopping in ${STOP_GRACE_MS}ms")
        mainHandler.postDelayed(idleStopRunnable, STOP_GRACE_MS)
    }

    /** Incoming LAN file sink: app-private `files/incoming/<validated name>`. */
    private fun openIncomingFile(header: FileTransferHeader): FileSink? = try {
        val dir = File(filesDir, "incoming").apply { mkdirs() }
        RandomAccessFileSink(File(dir, header.fileName))
    } catch (e: Exception) {
        Log.w(TAG, "cannot open incoming file sink: ${e.javaClass.simpleName}")
        null
    }

    /** Apply a clipboard frame from the trusted LAN desktop (already echo-guarded). */
    private fun setDeviceClipboard(text: String) {
        try {
            val manager = getSystemService(ClipboardManager::class.java)
            manager.setPrimaryClip(ClipData.newPlainText("OpenMirror", text))
        } catch (e: Exception) {
            Log.w(TAG, "clipboard apply failed: ${e.javaClass.simpleName}")
        }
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

    private fun stopPendingIntent(): PendingIntent = PendingIntent.getBroadcast(
        this,
        1,
        Intent(ACTION_STOP_MIRRORING).setPackage(packageName),
        PendingIntent.FLAG_IMMUTABLE,
    )

    private fun buildNotification(): Notification {
        return Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("OpenMirror")
            .setContentText("Screen mirroring active")
            .setSmallIcon(android.R.drawable.ic_menu_share)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Stop", stopPendingIntent()).build())
            .build()
    }
    
    /**
     * P1: SAS notification with explicit-trust action. Untrusted peers get a
     * "Trust" button (fail closed until the user compares SAS on both screens
     * and confirms); trusted peers see a plain status notification.
     */
    private fun updateNotificationWithSAS(fingerprint: String?, trusted: Boolean) {
        val nm = getSystemService(NotificationManager::class.java)
        val builder = Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(if (trusted) android.R.drawable.ic_lock_lock else android.R.drawable.ic_lock_idle_lock)
            .setOngoing(true)
        if (trusted) {
            // G1: name the desktop in the notification while it is in use.
            builder.setContentTitle(
                if (peerName != null) "OpenMirror — In use by $peerName"
                else "OpenMirror — Trusted desktop"
            )
            val controlStatus =
                if (InjectorBridge.isConfigured()) "control enabled" else "control unavailable"
            builder.setContentText("SAS: ${fingerprint ?: "..."} · $controlStatus")
        } else {
            val confirmIntent = PendingIntent.getBroadcast(
                this,
                0,
                Intent(ACTION_TRUST_DESKTOP).setPackage(packageName),
                PendingIntent.FLAG_IMMUTABLE,
            )
            builder
                .setContentTitle("OpenMirror — Confirm desktop")
                .setContentText("SAS: ${fingerprint ?: "..."} — compare with desktop, then trust")
                .addAction(Notification.Action.Builder(null, "Trust", confirmIntent).build())
        }
        builder.addAction(Notification.Action.Builder(null, "Stop", stopPendingIntent()).build())
        nm.notify(NOTIFICATION_ID, builder.build())
    }

    companion object {
        private const val TAG = "OpenMirrorService"
        private const val CHANNEL_ID = "openmirror_mirroring"
        private const val NOTIFICATION_ID = 1
        // P1: explicit confirmation action — pins the current handshake peer.
        private const val ACTION_TRUST_DESKTOP = "com.openmirror.server.TRUST_DESKTOP"
        private const val ACTION_STOP_MIRRORING = "com.openmirror.server.STOP_MIRRORING"
        private const val STOP_GRACE_MS = 10_000L
        // F1: signature permission guarding TRUST_DESKTOP delivery on pre-API 33
        // (declared in AndroidManifest.xml). Only this app's signing key can
        // hold it, so only this app can send the trust-confirmation broadcast.
        const val TRUST_PERMISSION = "com.openmirror.server.permission.TRUST"
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_RESULT_DATA = "result_data"
        const val EXTRA_WIDTH = "display_width"
        const val EXTRA_HEIGHT = "display_height"
        const val EXTRA_DENSITY = "display_density"
        const val EXTRA_INJECTOR_PORT = "injector_port"
        const val EXTRA_INJECTOR_TOKEN = "injector_token"
        const val EXTRA_PAIRING_URI = "pairing_uri"
    }
}
