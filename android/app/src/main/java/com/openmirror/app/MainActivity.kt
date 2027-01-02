package com.openmirror.app

import android.Manifest
import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Activity
import android.app.AlertDialog
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.SurfaceTexture
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.hardware.usb.UsbAccessory
import android.hardware.usb.UsbManager
import android.provider.Settings
import android.media.projection.MediaProjectionManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.accessibility.AccessibilityManager
import android.view.TextureView
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import com.openmirror.protocol.TrustedPeer
import com.openmirror.protocol.VideoFeedback
import com.openmirror.protocol.VideoPacket
import com.openmirror.protocol.VideoPacketType
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.util.concurrent.Executor
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

private val INK = Color.parseColor("#0F172A")
private val MUTED = Color.parseColor("#64748B")
private val SUBTLE = Color.parseColor("#94A3B8")
private val LINE = Color.parseColor("#DBE2EA")
private val PAGE_TOP = Color.parseColor("#F8FAFC")
private val PAGE_BOTTOM = Color.parseColor("#EEF2F7")
private val BLUE_SOFT = Color.parseColor("#EFF6FF")
private val BLUE_STRONG = Color.parseColor("#1D4ED8")
private val GREEN_SOFT = Color.parseColor("#DCFCE7")
private val GREEN_STRONG = Color.parseColor("#16A34A")
private val USB_BUTTON_COLOR = Color.parseColor("#38BDF8")
private val USB_BUTTON_END = Color.parseColor("#2563EB")
private const val ACTION_USB_PERMISSION = "com.openmirror.app.USB_PERMISSION"
private const val USB_MANUFACTURER = "OpenMirror"
private const val USB_MODEL = "OpenMirror Host"

class MainActivity : ComponentActivity() {
    private lateinit var controller: CompanionController
    private lateinit var discovery: HostDiscovery
    private lateinit var connectivity: ConnectivityManager
    private lateinit var usbManager: UsbManager
    private var usbLink: UsbAccessoryLink? = null
    private val usbReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            when (intent?.action) {
                ACTION_USB_PERMISSION -> {
                    val accessory = accessoryExtra(intent)
                    if (intent.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false) &&
                        accessory != null
                    ) {
                        openUsbAccessory(accessory)
                    } else if (accessory != null) {
                        mainHandler.post {
                            if (!isDestroyed) {
                                AlertDialog.Builder(this@MainActivity)
                                    .setTitle("USB access denied")
                                    .setMessage("Allow USB access to connect to your desktop over the cable.")
                                    .setPositiveButton("OK", null)
                                    .show()
                            }
                        }
                    }
                }
                UsbManager.ACTION_USB_ACCESSORY_DETACHED -> {
                    usbLink?.close()
                    usbLink = null
                    runOnController { controller.onUsbDetached() }
                }
            }
        }
    }
    private val executor = Executors.newSingleThreadExecutor()
    private val mainHandler = Handler(Looper.getMainLooper())
    private val mainExecutor = Executor { command -> mainHandler.post(command) }

    private val uiState = CompanionUiState()
    private var startupBlocked = false
    private var scannerVisible = false
    private var scannerHandled = false
    private var cameraProvider: ProcessCameraProvider? = null
    private var cameraExecutor: ExecutorService? = null
    private var scannerTexture: TextureView? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var captureRequestPending = false
    @Volatile
    private var captureActive = false
    private val pendingVideoConfig = AtomicReference<VideoPacket?>(null)
    private val pendingVideoKeyframe = AtomicReference<VideoPacket?>(null)
    private val pendingVideoFrame = AtomicReference<VideoPacket?>(null)
    private val videoSendScheduled = AtomicBoolean(false)

    private val videoCapture = object : VideoCaptureControl {
        override fun start() {
            mainHandler.post { requestCapture() }
        }

        override fun stop() {
            mainHandler.post { stopCapture() }
        }

        override fun onFeedback(feedback: VideoFeedback) {
            VideoCaptureBridge.onFeedback?.invoke(feedback)
        }
    }

    private val projectionConsentLauncher =
        registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
            if (!captureRequestPending) return@registerForActivityResult
            captureRequestPending = false
            val data = result.data
            if (result.resultCode == Activity.RESULT_OK && data != null) {
                startMirrorService(result.resultCode, data)
            } else {
                onCaptureFailure("Screen capture permission was denied.")
            }
        }

    private val notificationPermissionLauncher =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { _ ->
            launchProjectionConsent()
        }

    private val cameraPermissionLauncher =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            if (granted) {
                showScanner()
            } else {
                showCameraError("Camera permission is required to scan the QR code.")
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val identityManager = IdentityManager(KeystoreIdentityStore(this))
        val trustStore = try {
            FileTrustStore(File(filesDir, "trust.json"))
        } catch (e: Exception) {
            startupBlocked = true
            val view = TextView(this).apply {
                text = "Could not read saved Trust: ${e.message ?: e.javaClass.simpleName}\n" +
                    "Fix or remove files/trust.json, then reopen OpenMirror."
                textSize = 16f
                setTextColor(INK)
                setPadding(48, 48, 48, 48)
                gravity = Gravity.CENTER
            }
            setContentView(view)
            return
        }
        controller = CompanionController(
            identityManager = identityManager,
            trustStore = trustStore,
            connector = TcpLinkConnector(),
            listener = { state ->
                mainHandler.post {
                    if (!isDestroyed && !scannerVisible) render(state)
                }
            },
            deviceName = Build.MODEL,
            videoCapture = videoCapture,
            controlInjector = ControlAccessibilityBridge,
            onSessionEnded = { ControlAccessibilityBridge.restoreRotation() },
        )
        VideoCaptureBridge.onPacket = { packet -> offerVideoPacket(packet) }
        VideoCaptureBridge.onError = { message ->
            runOnController { controller.captureFailed(message) }
        }
        VideoCaptureBridge.onEndSession = {
            runOnController { controller.endSession() }
        }
        MirrorNotificationBridge.onPosted = { candidate ->
            runOnController { controller.onNotificationPosted(candidate) }
        }
        MirrorNotificationBridge.onRemoved = { key ->
            runOnController { controller.onNotificationRemoved(key) }
        }
        discovery = NsdDiscovery(this)
        connectivity = getSystemService(ConnectivityManager::class.java)
        usbManager = getSystemService(UsbManager::class.java)
        val usbFilter = IntentFilter().apply {
            addAction(ACTION_USB_PERMISSION)
            addAction(UsbManager.ACTION_USB_ACCESSORY_DETACHED)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(usbReceiver, usbFilter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("UnspecifiedRegisterReceiverFlag")
            registerReceiver(usbReceiver, usbFilter)
        }
        render(controller.state)
        handleUsbIntent(intent)
        handleAdbIntent(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (startupBlocked) return
        setIntent(intent)
        handleUsbIntent(intent)
        handleAdbIntent(intent)
    }

    private fun handleAdbIntent(intent: Intent?) {
        if (intent == null) return
        val request = AdbLaunch.parse(
            intent.getStringExtra(AdbLaunch.EXTRA_PORT),
            intent.getStringExtra(AdbLaunch.EXTRA_PAIRING_PAYLOAD),
        ) ?: return
        runOnController { controller.onAdbLaunch(request.port, request.pairingPayload) }
    }

    private fun accessoryExtra(intent: Intent): UsbAccessory? =
        if (Build.VERSION.SDK_INT >= 33) {
            intent.getParcelableExtra(UsbManager.EXTRA_ACCESSORY, UsbAccessory::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra(UsbManager.EXTRA_ACCESSORY)
        }

    private fun handleUsbIntent(intent: Intent?) {
        if (intent?.action == UsbManager.ACTION_USB_ACCESSORY_ATTACHED) {
            accessoryExtra(intent)?.let { requestOrOpenUsbAccessory(it) }
        }
    }

    private fun attachedOpenMirrorAccessory(): UsbAccessory? =
        runCatching { usbManager.accessoryList }
            .getOrNull()
            ?.firstOrNull { it.manufacturer == USB_MANUFACTURER && it.model == USB_MODEL }

    private fun requestOrOpenUsbAccessory(accessory: UsbAccessory) {
        if (usbManager.hasPermission(accessory)) {
            openUsbAccessory(accessory)
            return
        }
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or
            (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        val permissionIntent = PendingIntent.getBroadcast(
            this,
            0,
            Intent(ACTION_USB_PERMISSION).setPackage(packageName),
            flags,
        )
        usbManager.requestPermission(accessory, permissionIntent)
    }

    private fun openUsbAccessory(accessory: UsbAccessory) {
        if (isDestroyed || isFinishing) return
        val descriptor = try {
            usbManager.openAccessory(accessory)
        } catch (_: Exception) {
            null
        }
        if (descriptor == null) {
            AlertDialog.Builder(this)
                .setTitle("USB unavailable")
                .setMessage("Could not open the USB Link. Replug the cable and try again.")
                .setPositiveButton("OK", null)
                .show()
            return
        }
        usbLink?.close()
        val link = UsbAccessoryLink(
            FileInputStream(descriptor.fileDescriptor),
            FileOutputStream(descriptor.fileDescriptor),
            descriptor,
        )
        usbLink = link
        runOnController { controller.onUsbAttached(link) }
    }

    override fun onStart() {
        super.onStart()
        if (startupBlocked) return
        discovery.start { endpoint, identity ->
            runOnController { controller.onDiscoveredEndpoint(endpoint, identity) }
        }
        registerNetworkCallback()
        if (usbLink == null) {
            attachedOpenMirrorAccessory()?.let { requestOrOpenUsbAccessory(it) }
        }
        runOnController { controller.autoReconnect() }
    }

    override fun onResume() {
        super.onResume()
        if (startupBlocked) return
        ControlAccessibilityBridge.retryPendingRestore()
        if (!scannerVisible) render(controller.state)
    }

    override fun onStop() {
        super.onStop()
        if (startupBlocked) return
        discovery.stop()
        unregisterNetworkCallback()
        if (scannerVisible) {
            closeScanner()
            render(controller.state)
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        if (startupBlocked) {
            executor.shutdownNow()
            return
        }
        closeScanner()
        runCatching { unregisterReceiver(usbReceiver) }
        usbLink?.close()
        usbLink = null
        controller.shutdown()
        stopCaptureServiceNow()
        VideoCaptureBridge.onPacket = null
        VideoCaptureBridge.onError = null
        VideoCaptureBridge.onEndSession = null
        MirrorNotificationBridge.onPosted = null
        MirrorNotificationBridge.onRemoved = null
        executor.shutdownNow()
        discovery.stop()
    }

    // ---- Screen capture (MediaProjection + foreground service) ----

    private fun requestCapture() {
        if (isDestroyed || isFinishing) return
        if (captureActive || captureRequestPending) return
        captureRequestPending = true
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            launchProjectionConsent()
        }
    }

    private fun launchProjectionConsent() {
        if (!captureRequestPending) return
        try {
            val manager = getSystemService(MediaProjectionManager::class.java)
            if (manager == null) {
                captureRequestPending = false
                onCaptureFailure("Screen capture is unavailable on this device.")
                return
            }
            projectionConsentLauncher.launch(manager.createScreenCaptureIntent())
        } catch (e: Exception) {
            captureRequestPending = false
            onCaptureFailure("Screen capture failed: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun startMirrorService(resultCode: Int, data: Intent) {
        if (isDestroyed) return
        captureRequestPending = false
        captureActive = true
        val intent = Intent(this, MirrorForegroundService::class.java).apply {
            putExtra(MirrorForegroundService.EXTRA_RESULT_CODE, resultCode)
            putExtra(MirrorForegroundService.EXTRA_RESULT_DATA, data)
        }
        try {
            if (Build.VERSION.SDK_INT >= 26) {
                startForegroundService(intent)
            } else {
                startService(intent)
            }
        } catch (e: Exception) {
            captureActive = false
            onCaptureFailure("Could not start screen capture: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun onCaptureFailure(message: String) {
        captureRequestPending = false
        clearPendingVideo()
        runOnController { controller.captureFailed(message) }
    }

    private fun stopCapture() {
        captureRequestPending = false
        clearPendingVideo()
        if (captureActive) {
            captureActive = false
            stopService(Intent(this, MirrorForegroundService::class.java))
        }
    }

    private fun stopCaptureServiceNow() {
        captureRequestPending = false
        clearPendingVideo()
        captureActive = false
        stopService(Intent(this, MirrorForegroundService::class.java))
    }

    private fun clearPendingVideo() {
        pendingVideoConfig.set(null)
        pendingVideoKeyframe.set(null)
        pendingVideoFrame.set(null)
    }

    private fun offerVideoPacket(packet: VideoPacket) {
        if (!captureActive) return
        when {
            packet.type == VideoPacketType.CONFIG -> {
                // A new Config starts a new geometry: discard older frames until its keyframe.
                pendingVideoConfig.set(packet)
                pendingVideoKeyframe.set(null)
                pendingVideoFrame.set(null)
            }
            packet.keyframe -> {
                pendingVideoKeyframe.set(packet)
                pendingVideoFrame.set(null)
            }
            pendingVideoKeyframe.get() == null && pendingVideoConfig.get() == null ->
                pendingVideoFrame.set(packet)
        }
        scheduleVideoSend()
    }

    private fun scheduleVideoSend() {
        if (!videoSendScheduled.compareAndSet(false, true)) return
        // One packet per turn so controller commands never queue behind continuous frames.
        val task = Runnable {
            try {
                val next = pendingVideoConfig.getAndSet(null)
                    ?: pendingVideoKeyframe.getAndSet(null)
                    ?: pendingVideoFrame.getAndSet(null)
                next?.let { controller.sendVideoPacket(it) }
            } finally {
                videoSendScheduled.set(false)
            }
            if (pendingVideoConfig.get() != null ||
                pendingVideoKeyframe.get() != null ||
                pendingVideoFrame.get() != null
            ) {
                scheduleVideoSend()
            }
        }
        if (executor.isShutdown) {
            videoSendScheduled.set(false)
        } else {
            runCatching { executor.execute(task) }.onFailure { videoSendScheduled.set(false) }
        }
    }

    private fun runOnController(action: () -> Unit) {
        if (executor.isShutdown) return
        runCatching { executor.execute(action) }
    }

    private fun registerNetworkCallback() {
        if (networkCallback != null) return
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                runOnController { controller.autoReconnect() }
            }
        }
        networkCallback = callback
        runCatching { connectivity.registerDefaultNetworkCallback(callback) }
    }

    private fun unregisterNetworkCallback() {
        val callback = networkCallback ?: return
        networkCallback = null
        runCatching { connectivity.unregisterNetworkCallback(callback) }
    }

    private fun render(state: CompanionState) {
        if (isDestroyed) return
        when (state) {
            CompanionState.Pairing -> setContentView(buildPairingView())
            is CompanionState.AwaitingSas -> setContentView(buildSasView(state))
            is CompanionState.Connecting -> setContentView(buildConnectingView(state))
            is CompanionState.Connected -> setContentView(buildConnectedView(state))
            is CompanionState.Failed -> setContentView(buildFailedView(state.message))
        }
    }

    // ---- Pairing card ----

    private fun buildPairingView(): View {
        val (root, content) = pageWithContent(paddingTop = 48)
        content.addView(brandRow())
        content.addView(title("Pair with your desktop"), matchTop(30))
        content.addView(
            description("Connect once, then your phone reconnects over Wi-Fi automatically."),
            matchTop(10),
        )
        content.addView(
            actionButton("Scan QR code", R.drawable.ic_qr, primary = true) { requestScanner() },
            matchTop(24),
        )
        content.addView(
            actionButton("Connect with USB", R.drawable.ic_usb, primary = false) { showUsbHelp() },
            matchTop(10),
        )
        content.addView(permissionsSection(), matchTop(24))
        val hosts = controller.trustedHosts().sortedByDescending { it.pairedAt }
        if (hosts.isNotEmpty()) {
            content.addView(
                collapsibleSection(
                    titleText = "Trusted desktops",
                    subtitle = "${hosts.size} saved",
                    section = CompanionSection.TRUSTED_HOSTS,
                ) { hosts.map { trustedHostRow(it) } },
                matchTop(10),
            )
        }
        return root
    }

    private fun permissionsSection(): View = collapsibleSection(
        titleText = "Permissions & setup",
        subtitle = permissionsSummary(),
        section = CompanionSection.PERMISSIONS,
    ) {
        listOf(accessibilityCard(), rotationSettingsCard(), notificationAccessCard())
    }

    private fun permissionsSummary(): String {
        fun status(enabled: Boolean) = if (enabled) "on" else "off"
        return listOf(
            "Control ${status(isControlAccessibilityEnabled())}",
            "Rotation ${status(isWriteSettingsAllowed())}",
            "Notifications ${status(isNotificationAccessEnabled())}",
        ).joinToString(" · ")
    }

    private fun collapsibleSection(
        titleText: String,
        subtitle: String,
        section: CompanionSection,
        contentBuilder: () -> List<View>,
    ): LinearLayout {
        val expanded = uiState.isExpanded(section)
        val container = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = roundedBg(Color.WHITE, 14, LINE)
            setPadding(dp(14), dp(12), dp(12), dp(12))
            isClickable = true
            isFocusable = true
            contentDescription = "$titleText, $subtitle, ${if (expanded) "expanded" else "collapsed"}"
            setOnClickListener {
                uiState.toggle(section)
                render(controller.state)
            }
        }
        val labels = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        labels.addView(mediumText(titleText, 13f, INK))
        labels.addView(plainText(subtitle, 11f, MUTED), matchTop(2))
        header.addView(labels)
        header.addView(
            plainText(if (expanded) "▾" else "▸", 18f, SUBTLE).apply {
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply { marginStart = dp(10) }
            },
        )
        container.addView(header)
        if (expanded) {
            contentBuilder().forEach { view ->
                container.addView(view, matchTop(10))
            }
        }
        return container
    }

    private fun trustedHostRow(host: TrustedPeer): View {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = roundedBg(Color.WHITE, 14, LINE)
            setPadding(dp(14), dp(12), dp(10), dp(12))
        }
        val labels = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        labels.addView(mediumText(host.name, 13f, INK))
        val subtitle = host.endpoint?.let { "Last connected · ${it.address}" } ?: "Last connected"
        labels.addView(plainText(subtitle, 11f, SUBTLE), matchTop(2))
        row.addView(labels)
        row.addView(
            pillText("Forget", MUTED, Color.TRANSPARENT) { confirmForget(host) },
        )
        row.addView(
            pillText("Reconnect", BLUE_STRONG, BLUE_SOFT) {
                runOnController { controller.reconnect(host) }
            },
        )
        return row
    }

    private fun confirmForget(host: TrustedPeer) {
        AlertDialog.Builder(this)
            .setTitle("Forget ${host.name}?")
            .setMessage("You will need to pair with this desktop again.")
            .setPositiveButton("Forget") { _, _ ->
                runOnController {
                    controller.forgetHost(host.publicKey).onFailure { error ->
                        mainHandler.post {
                            if (!isDestroyed) {
                                AlertDialog.Builder(this@MainActivity)
                                    .setTitle("Could not forget desktop")
                                    .setMessage(
                                        error.message?.takeIf { it.isNotBlank() }
                                            ?: "Could not update saved trust.",
                                    )
                                    .setPositiveButton("OK", null)
                                    .show()
                            }
                        }
                    }
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun showUsbHelp() {
        val accessory = attachedOpenMirrorAccessory()
        if (accessory != null && usbLink == null) {
            requestOrOpenUsbAccessory(accessory)
            return
        }
        AlertDialog.Builder(this)
            .setTitle("Connect with USB")
            .setMessage(
                "Plug your phone into your desktop with a USB cable. OpenMirror opens " +
                    "automatically when the desktop starts USB Link. On Windows, install " +
                    "the one-time WinUSB driver with Zadig first.",
            )
            .setPositiveButton("OK", null)
            .show()
    }

    // ---- SAS confirmation ----

    private fun buildSasView(state: CompanionState.AwaitingSas): View {
        val (root, content) = pageWithContent(paddingTop = 50)
        content.addView(brandRow())
        content.addView(title("Confirm pairing"), matchTop(34))
        content.addView(
            description(
                "Check that this 6-digit SAS matches the one shown on ${state.hostName}.",
            ),
            matchTop(10),
        )
        val digits = TextView(this).apply {
            text = state.sasDigits.chunked(3).joinToString(" ")
            textSize = 38f
            setTextColor(INK)
            typeface = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)
            letterSpacing = 0.08f
            gravity = Gravity.CENTER
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { topMargin = dp(28) }
        }
        content.addView(digits)
        content.addView(
            TextView(this).apply {
                text = state.sasWords
                textSize = 12f
                setTextColor(SUBTLE)
                gravity = Gravity.CENTER
                layoutParams = matchTop(6)
            },
        )
        val status = TextView(this).apply {
            textSize = 12f
            setTextColor(MUTED)
            gravity = Gravity.CENTER
            visibility = View.GONE
            layoutParams = matchTop(16)
        }
        content.addView(status)
        lateinit var confirm: LinearLayout
        lateinit var reject: LinearLayout
        confirm = actionButton("Confirm", R.drawable.ic_check, primary = true) {
            status.text = "Waiting for your desktop to confirm…"
            status.visibility = View.VISIBLE
            confirm.isEnabled = false
            confirm.alpha = 0.6f
            reject.isEnabled = false
            reject.alpha = 0.6f
            runOnController { controller.confirmSas() }
        }
        reject = actionButton("Reject", null, primary = false) {
            confirm.isEnabled = false
            reject.isEnabled = false
            runOnController { controller.rejectSas() }
        }
        confirm.layoutParams = matchTop(26)
        reject.layoutParams = matchTop(10)
        content.addView(confirm)
        content.addView(reject)
        return root
    }

    // ---- Reconnecting / session shell ----

    private fun buildConnectingView(state: CompanionState.Connecting): View {
        val root = pageRoot()
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(24), dp(24), dp(24), dp(24))
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        column.addView(
            ProgressBar(this).apply {
                indeterminateTintList = ColorStateList.valueOf(INK)
            },
        )
        val heading = if (state.reconnecting) {
            "Reconnecting to ${state.hostName}"
        } else {
            "Connecting to ${state.hostName}"
        }
        column.addView(
            title(heading).apply {
                gravity = Gravity.CENTER
                layoutParams = matchTop(20)
            },
        )
        column.addView(
            description(
                if (state.viaUsb) {
                    "Looking for your trusted desktop over USB."
                } else {
                    "Looking for your trusted desktop on this network."
                },
            ).apply {
                gravity = Gravity.CENTER
                layoutParams = matchTop(8)
            },
        )
        root.addView(column)
        return root
    }

    private fun buildConnectedView(state: CompanionState.Connected): View {
        val (root, content) = pageWithContent(paddingTop = 56)
        content.addView(brandRow())
        val ring = FrameLayout(this).apply {
            background = circleBg(GREEN_SOFT)
            layoutParams = LinearLayout.LayoutParams(dp(68), dp(68)).apply {
                topMargin = dp(32)
                gravity = Gravity.CENTER_HORIZONTAL
            }
        }
        ring.addView(
            ImageView(this).apply {
                setImageResource(R.drawable.ic_check)
                imageTintList = ColorStateList.valueOf(GREEN_STRONG)
                layoutParams = FrameLayout.LayoutParams(dp(30), dp(30), Gravity.CENTER)
            },
        )
        content.addView(ring)
        content.addView(
            title("Mirroring to ${state.host.name}").apply {
                gravity = Gravity.CENTER
                layoutParams = matchTop(22)
            },
        )
        content.addView(
            description("Your phone screen is being mirrored to ${state.host.name}.").apply {
                gravity = Gravity.CENTER
                layoutParams = matchTop(8)
            },
        )
        val end = actionButton("End session", null, primary = false) {
            runOnController { controller.endSession() }
        }
        end.layoutParams = LinearLayout.LayoutParams(dp(190), dp(52)).apply {
            topMargin = dp(24)
            gravity = Gravity.CENTER_HORIZONTAL
        }
        content.addView(end)
        content.addView(permissionsSection(), matchTop(24))
        return root
    }

    // ---- Accessibility onboarding ----

    private fun isControlAccessibilityEnabled(): Boolean {
        val manager = getSystemService(AccessibilityManager::class.java) ?: return false
        if (!manager.isEnabled) return false
        val serviceName = ControlAccessibilityService::class.java.name
        val shortName = "$packageName/.${ControlAccessibilityService::class.java.simpleName}"
        return manager
            .getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_ALL_MASK)
            .any { info ->
                val id = info.id ?: return@any false
                id == "$packageName/$serviceName" || id == shortName || id.endsWith("/$serviceName")
            }
    }

    private fun openAccessibilitySettings() {
        try {
            startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
        } catch (e: Exception) {
            AlertDialog.Builder(this)
                .setTitle("Accessibility settings unavailable")
                .setMessage(
                    "Open Android Settings > Accessibility > OpenMirror and enable control access.",
                )
                .setPositiveButton("OK", null)
                .show()
        }
    }

    private fun accessibilityCard(): View {
        val enabled = isControlAccessibilityEnabled()
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = roundedBg(if (enabled) GREEN_SOFT else BLUE_SOFT, 14, LINE)
            setPadding(dp(14), dp(12), dp(10), dp(12))
        }
        val labels = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        labels.addView(mediumText("Control access", 13f, INK))
        labels.addView(
            plainText(
                if (enabled) {
                    "Accessibility is enabled. Touch, scroll and keyboard control are ready."
                } else {
                    "Enable Accessibility once so your desktop can tap, scroll and type on this phone."
                },
                11f,
                MUTED,
            ).apply { setLineSpacing(0f, 1.15f) },
            matchTop(3),
        )
        row.addView(labels)
        if (!enabled) {
            row.addView(
                pillText("Enable", BLUE_STRONG, Color.WHITE) { openAccessibilitySettings() },
            )
        } else {
            row.addView(
                pillText("Settings", MUTED, Color.TRANSPARENT) { openAccessibilitySettings() },
            )
        }
        return row
    }

    // ---- Rotation system-settings special access ----

    private fun isWriteSettingsAllowed(): Boolean = Settings.System.canWrite(this)

    private fun openWriteSettings() {
        try {
            startActivity(
                Intent(
                    Settings.ACTION_MANAGE_WRITE_SETTINGS,
                    Uri.parse("package:$packageName"),
                ),
            )
        } catch (e: Exception) {
            try {
                startActivity(Intent(Settings.ACTION_SETTINGS))
            } catch (_: Exception) {
                AlertDialog.Builder(this)
                    .setTitle("System settings unavailable")
                    .setMessage(
                        "Open Android Settings > Apps > OpenMirror > Special app access > " +
                            "Modify system settings.",
                    )
                    .setPositiveButton("OK", null)
                    .show()
            }
        }
    }

    private fun rotationSettingsCard(): View {
        val allowed = isWriteSettingsAllowed()
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = roundedBg(if (allowed) GREEN_SOFT else BLUE_SOFT, 14, LINE)
            setPadding(dp(14), dp(12), dp(10), dp(12))
        }
        val labels = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        labels.addView(mediumText("Rotation control", 13f, INK))
        labels.addView(
            plainText(
                if (allowed) {
                    "Modify system settings is allowed. Rotate switches orientation and pauses " +
                        "auto-rotate; prior auto-rotate and rotation are restored when the Mirror " +
                        "Session ends."
                } else {
                    "Allow Modify system settings so Rotate can switch orientation without root " +
                        "or ADB. Rotate pauses auto-rotate, then restores prior rotation when the " +
                        "session ends."
                },
                11f,
                MUTED,
            ).apply { setLineSpacing(0f, 1.15f) },
            matchTop(3),
        )
        row.addView(labels)
        if (!allowed) {
            row.addView(
                pillText("Allow", BLUE_STRONG, Color.WHITE) { openWriteSettings() },
            )
        } else {
            row.addView(
                pillText("Settings", MUTED, Color.TRANSPARENT) { openWriteSettings() },
            )
        }
        return row
    }

    // ---- Notification access (optional Mirror Notifications) ----

    private fun isNotificationAccessEnabled(): Boolean {
        val manager = getSystemService(NotificationManager::class.java) ?: return false
        val component = ComponentName(this, MirrorNotificationListenerService::class.java)
        if (Build.VERSION.SDK_INT >= 27) {
            return manager.isNotificationListenerAccessGranted(component)
        }
        @Suppress("DEPRECATION")
        val enabled = Settings.Secure.getString(
            contentResolver,
            "enabled_notification_listeners",
        ) ?: return false
        return enabled.split(':')
            .mapNotNull { ComponentName.unflattenFromString(it) }
            .contains(component)
    }

    private fun openNotificationAccessSettings() {
        try {
            startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
        } catch (e: Exception) {
            AlertDialog.Builder(this)
                .setTitle("Notification access settings unavailable")
                .setMessage(
                    "Open Android Settings > Notifications > Device & app notifications and " +
                        "allow OpenMirror.",
                )
                .setPositiveButton("OK", null)
                .show()
        }
    }

    private fun notificationAccessCard(): View {
        val enabled = isNotificationAccessEnabled()
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = roundedBg(if (enabled) GREEN_SOFT else BLUE_SOFT, 14, LINE)
            setPadding(dp(14), dp(12), dp(10), dp(12))
        }
        val labels = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        labels.addView(mediumText("Notification access", 13f, INK))
        labels.addView(
            plainText(
                if (enabled) {
                    "Notification access is enabled. New phone alerts appear as Mirror " +
                        "Notifications on your desktop while mirroring."
                } else {
                    "Allow notification access to show new phone alerts as Mirror Notifications " +
                        "while mirroring. Pairing, mirroring and control work without it."
                },
                11f,
                MUTED,
            ).apply { setLineSpacing(0f, 1.15f) },
            matchTop(3),
        )
        row.addView(labels)
        if (!enabled) {
            row.addView(
                pillText("Allow", BLUE_STRONG, Color.WHITE) { openNotificationAccessSettings() },
            )
        } else {
            row.addView(
                pillText("Settings", MUTED, Color.TRANSPARENT) { openNotificationAccessSettings() },
            )
        }
        return row
    }

    // ---- Error / failed ----

    private fun buildFailedView(message: String): View {
        val (root, content) = pageWithContent(paddingTop = 56)
        content.addView(brandRow())
        val heading = if (message.contains("capture", ignoreCase = true) ||
            message.contains("screen", ignoreCase = true)
        ) {
            "Screen sharing failed"
        } else {
            "Couldn't connect"
        }
        content.addView(title(heading), matchTop(34))
        content.addView(description(message), matchTop(10))
        content.addView(
            actionButton("Try again", null, primary = true) {
                runOnController { controller.retry() }
            },
            matchTop(26),
        )
        val trustedHosts = controller.trustedHosts().sortedByDescending { it.pairedAt }
        trustedHosts.forEach { host ->
            val label = host.name.ifBlank { "desktop" }
            content.addView(
                actionButton("Reconnect to $label", null, primary = false) {
                    runOnController { controller.reconnect(host) }
                },
                matchTop(10),
            )
        }
        val forgetHost = controller.reconnectTarget()
        if (forgetHost != null) {
            content.addView(
                actionButton("Forget desktop", null, primary = false) {
                    confirmForget(forgetHost)
                },
                matchTop(10),
            )
        }
        return root
    }

    // ---- Camera scanner ----

    private fun requestScanner() {
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            showScanner()
        } else {
            cameraPermissionLauncher.launch(Manifest.permission.CAMERA)
        }
    }

    private fun showScanner() {
        if (scannerVisible) return
        scannerVisible = true
        scannerHandled = false
        val root = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        applyInsets(root)
        val textureView = TextureView(this).apply {
            surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                override fun onSurfaceTextureAvailable(
                    surface: SurfaceTexture,
                    width: Int,
                    height: Int,
                ) {
                    bindCamera(this@apply)
                }

                override fun onSurfaceTextureSizeChanged(
                    surface: SurfaceTexture,
                    width: Int,
                    height: Int,
                ) = Unit

                override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean = true

                override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = Unit
            }
        }
        scannerTexture = textureView
        root.addView(
            textureView,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        root.addView(
            ScannerOverlay(this),
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(dp(20), dp(16), dp(20), dp(14))
            background = roundedBg(Color.parseColor("#D90B1120"), 20)
        }
        panel.addView(
            TextView(this).apply {
                text = "Scan the QR code on your desktop"
                textSize = 17f
                setTextColor(Color.WHITE)
                gravity = Gravity.CENTER
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            },
        )
        panel.addView(
            TextView(this).apply {
                text = "Align the QR inside the frame and hold steady. It scans automatically."
                textSize = 12f
                setTextColor(Color.parseColor("#CBD5E1"))
                gravity = Gravity.CENTER
                setLineSpacing(0f, 1.15f)
                layoutParams = matchTop(6)
            },
        )
        panel.addView(
            TextView(this).apply {
                text = "Cancel"
                textSize = 13f
                setTextColor(Color.WHITE)
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                gravity = Gravity.CENTER
                isClickable = true
                isFocusable = true
                background = RippleDrawable(
                    ColorStateList.valueOf(0x33FFFFFF),
                    roundedBg(Color.parseColor("#1FFFFFFF"), 12),
                    null,
                )
                setPadding(dp(28), dp(10), dp(28), dp(10))
                setOnClickListener {
                    closeScanner()
                    render(controller.state)
                }
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply { topMargin = dp(12) }
            },
        )
        root.addView(
            panel,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM,
            ).apply { setMargins(dp(20), 0, dp(20), dp(24)) },
        )
        setContentView(root)
    }

    private fun bindCamera(textureView: TextureView) {
        val providerFuture = ProcessCameraProvider.getInstance(this)
        providerFuture.addListener(
            {
                if (!scannerVisible) return@addListener
                try {
                    val provider = providerFuture.get()
                    cameraProvider = provider
                    val preview = Preview.Builder().build()
                    preview.setSurfaceProvider { request ->
                        val surfaceTexture = textureView.surfaceTexture
                        if (surfaceTexture == null || !textureView.isAvailable) {
                            request.willNotProvideSurface()
                        } else {
                            val surface = android.view.Surface(surfaceTexture)
                            request.provideSurface(surface, mainExecutor) { surface.release() }
                        }
                    }
                    val analysisExecutor = Executors.newSingleThreadExecutor()
                    cameraExecutor = analysisExecutor
                    val analysis = ImageAnalysis.Builder()
                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                        .build()
                        .also {
                            it.setAnalyzer(
                                analysisExecutor,
                                QrAnalyzer { text ->
                                    mainHandler.post { onQrDecoded(text) }
                                },
                            )
                        }
                    provider.unbindAll()
                    provider.bindToLifecycle(
                        this,
                        CameraSelector.DEFAULT_BACK_CAMERA,
                        preview,
                        analysis,
                    )
                } catch (e: Exception) {
                    showCameraError("Camera unavailable: ${e.message ?: e.javaClass.simpleName}")
                }
            },
            mainExecutor,
        )
    }

    private fun onQrDecoded(text: String) {
        if (!scannerVisible || scannerHandled) return
        scannerHandled = true
        closeScanner()
        render(controller.state)
        runOnController { controller.pairFromQr(text) }
    }

    private fun closeScanner() {
        scannerVisible = false
        scannerTexture?.surfaceTextureListener = null
        scannerTexture = null
        runCatching { cameraProvider?.unbindAll() }
        cameraProvider = null
        cameraExecutor?.shutdownNow()
        cameraExecutor = null
    }

    private fun showCameraError(message: String) {
        closeScanner()
        val (root, content) = pageWithContent(paddingTop = 56)
        content.addView(brandRow())
        content.addView(title("Camera unavailable"), matchTop(34))
        content.addView(description(message), matchTop(10))
        content.addView(
            actionButton("Retry", null, primary = true) { requestScanner() },
            matchTop(26),
        )
        content.addView(
            actionButton("Back", null, primary = false) {
                render(controller.state)
            },
            matchTop(10),
        )
        setContentView(root)
    }

    // ---- Shared view helpers ----

    private fun pageRoot(): FrameLayout = FrameLayout(this).apply {
        background = GradientDrawable(
            GradientDrawable.Orientation.TOP_BOTTOM,
            intArrayOf(PAGE_TOP, PAGE_BOTTOM),
        )
        applyInsets(this)
    }

    private fun pageWithContent(paddingTop: Int): Pair<FrameLayout, LinearLayout> {
        val root = pageRoot()
        val scroll = ScrollView(this).apply {
            isFillViewport = true
            clipToPadding = false
        }
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(paddingTop), dp(24), dp(32))
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }
        scroll.addView(content)
        root.addView(
            scroll,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        return root to content
    }

    private fun applyInsets(root: View) {
        root.setOnApplyWindowInsetsListener { view, insets ->
            if (Build.VERSION.SDK_INT >= 30) {
                val bars = insets.getInsets(WindowInsets.Type.systemBars())
                view.setPadding(0, bars.top, 0, bars.bottom)
            } else {
                @Suppress("DEPRECATION")
                view.setPadding(
                    0,
                    insets.systemWindowInsetTop,
                    0,
                    insets.systemWindowInsetBottom,
                )
            }
            insets
        }
    }

    private fun brandRow(): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        addView(
            View(this@MainActivity).apply {
                background = GradientDrawable(
                    GradientDrawable.Orientation.TL_BR,
                    intArrayOf(USB_BUTTON_COLOR, USB_BUTTON_END),
                ).apply { cornerRadius = dp(9).toFloat() }
                layoutParams = LinearLayout.LayoutParams(dp(30), dp(30))
            },
        )
        addView(
            mediumText("OpenMirror", 17f, INK).apply {
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply { marginStart = dp(10) }
            },
        )
    }

    private fun title(text: String): TextView = TextView(this).apply {
        this.text = text
        textSize = 24f
        setTextColor(INK)
        typeface = Typeface.create("sans-serif", Typeface.BOLD)
        letterSpacing = -0.01f
        layoutParams = matchTop(0)
    }

    private fun description(text: String): TextView = TextView(this).apply {
        this.text = text
        textSize = 13f
        setTextColor(MUTED)
        setLineSpacing(0f, 1.25f)
        layoutParams = matchTop(0)
    }

    private fun mediumText(text: String, sizeSp: Float, color: Int): TextView = TextView(this).apply {
        this.text = text
        textSize = sizeSp
        setTextColor(color)
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }

    private fun plainText(text: String, sizeSp: Float, color: Int): TextView = TextView(this).apply {
        this.text = text
        textSize = sizeSp
        setTextColor(color)
    }

    private fun actionButton(
        text: String,
        iconRes: Int?,
        primary: Boolean,
        onClick: () -> Unit,
    ): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER
        isClickable = true
        isFocusable = true
        setOnClickListener { onClick() }
        val background = roundedBg(
            if (primary) INK else Color.WHITE,
            13,
            if (primary) null else LINE,
        )
        this.background = RippleDrawable(
            ColorStateList.valueOf(if (primary) 0x33FFFFFF else 0x140F172A),
            background,
            null,
        )
        layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            dp(52),
        )
        if (iconRes != null) {
            addView(
                ImageView(this@MainActivity).apply {
                    setImageResource(iconRes)
                    imageTintList = ColorStateList.valueOf(if (primary) Color.WHITE else INK)
                    layoutParams = LinearLayout.LayoutParams(dp(18), dp(18)).apply {
                        marginEnd = dp(8)
                    }
                },
            )
        }
        addView(
            TextView(this@MainActivity).apply {
                this.text = text
                textSize = 14f
                setTextColor(if (primary) Color.WHITE else INK)
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            },
        )
    }

    private fun pillText(
        text: String,
        textColor: Int,
        backgroundColor: Int,
        onClick: () -> Unit,
    ): TextView = TextView(this).apply {
        this.text = text
        textSize = 12f
        setTextColor(textColor)
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        gravity = Gravity.CENTER
        isClickable = true
        setOnClickListener { onClick() }
        if (backgroundColor == Color.TRANSPARENT) {
            setPadding(dp(8), dp(8), dp(8), dp(8))
        } else {
            setPadding(dp(12), dp(8), dp(12), dp(8))
            background = RippleDrawable(
                ColorStateList.valueOf(0x220F172A),
                roundedBg(backgroundColor, 8),
                null,
            )
        }
        layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
        )
    }

    private fun roundedBg(
        color: Int,
        radiusDp: Int,
        strokeColor: Int? = null,
    ): GradientDrawable = GradientDrawable().apply {
        shape = GradientDrawable.RECTANGLE
        setColor(color)
        cornerRadius = dp(radiusDp).toFloat()
        if (strokeColor != null) {
            setStroke(dp(1), strokeColor)
        }
    }

    private fun circleBg(color: Int): GradientDrawable = GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        setColor(color)
    }

    private fun matchTop(topDp: Int): LinearLayout.LayoutParams =
        LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
        ).apply { topMargin = dp(topDp) }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density + 0.5f).toInt()

    private inner class ScannerOverlay(context: Context) : View(context) {
        private val scrimPath = Path()
        private val scrimPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.FILL
            color = 0xA6000000.toInt()
        }
        private val borderPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            color = 0x66FFFFFF
            strokeWidth = dp(1).toFloat()
        }
        private val cornerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            color = Color.WHITE
            strokeWidth = dp(3).toFloat()
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }

        override fun onDraw(canvas: Canvas) {
            val w = width.toFloat()
            val h = height.toFloat()
            if (w <= 0f || h <= 0f) return
            val frame = ScannerOverlayLayout.viewfinder(
                w,
                h,
                resources.displayMetrics.density,
            )
            scrimPath.reset()
            scrimPath.fillType = Path.FillType.EVEN_ODD
            scrimPath.addRect(0f, 0f, w, h, Path.Direction.CW)
            scrimPath.addRect(
                frame.left,
                frame.top,
                frame.right,
                frame.bottom,
                Path.Direction.CCW,
            )
            canvas.drawPath(scrimPath, scrimPaint)
            canvas.drawRect(frame.left, frame.top, frame.right, frame.bottom, borderPaint)
            val c = minOf(dp(28).toFloat(), frame.width * 0.18f)
            canvas.drawLine(frame.left, frame.top + c, frame.left, frame.top, cornerPaint)
            canvas.drawLine(frame.left, frame.top, frame.left + c, frame.top, cornerPaint)
            canvas.drawLine(frame.right - c, frame.top, frame.right, frame.top, cornerPaint)
            canvas.drawLine(frame.right, frame.top, frame.right, frame.top + c, cornerPaint)
            canvas.drawLine(
                frame.left,
                frame.bottom - c,
                frame.left,
                frame.bottom,
                cornerPaint,
            )
            canvas.drawLine(frame.left, frame.bottom, frame.left + c, frame.bottom, cornerPaint)
            canvas.drawLine(
                frame.right - c,
                frame.bottom,
                frame.right,
                frame.bottom,
                cornerPaint,
            )
            canvas.drawLine(
                frame.right,
                frame.bottom,
                frame.right,
                frame.bottom - c,
                cornerPaint,
            )
        }
    }
}
