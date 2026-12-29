package com.openmirror.server

import android.annotation.SuppressLint
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import android.util.Log
import android.view.InputDevice
import android.view.InputEvent
import android.view.MotionEvent

/**
 * Parses `settings get global stay_on_while_plugged_in` so the exact original
 * bitmask can be restored; unknown values fail closed (null) instead of guessing.
 */
internal fun stayOnRestoreValue(raw: String?): Int? {
    val value = raw?.trim()?.toIntOrNull() ?: return null
    return if (value >= 0) value else null
}

/**
 * Injects input events using InputManager.injectInputEvent() via reflection.
 * Runs in the shell-UID helper (InjectorMain), whose uid holds INJECT_EVENTS.
 * The app itself cannot inject on stock devices; see InjectorBridge.
 */
object InputInjector {

    private const val TAG = "OpenMirrorInput"
    private var inputManager: Any? = null
    private var injectMethod: java.lang.reflect.Method? = null
    private var lastTouchX = 540f
    private var lastTouchY = 1200f
    private val keyRepeatTracker = KeyRepeatTracker()
    private val multiTouchPlanner = MultiTouchPlanner()
    private var multiTouchDownTime = 0L
    private var stayAwakeSessionActive = false
    private var stayAwakeOriginal: String? = null

    init {
        try {
            val imClass = Class.forName("android.hardware.input.InputManager")
            val getInstance = imClass.getMethod("getInstance")
            inputManager = getInstance.invoke(null)
            injectMethod = imClass.getMethod("injectInputEvent", InputEvent::class.java, Int::class.javaPrimitiveType)
            Log.i(TAG, "InputManager reflection initialized")
        } catch (e: Exception) {
            Log.w(TAG, "InputManager reflection failed: ${e.message}")
        }
    }

    fun injectTouch(action: Int, x: Float, y: Float) {
        val im = inputManager
        val method = injectMethod
        if (im == null || method == null) {
            Log.w(TAG, "injectTouch: InputManager not available")
            return
        }

        try {
            val now = SystemClock.uptimeMillis()

            val motionAction = when (action) {
                0 -> MotionEvent.ACTION_DOWN   // TouchAction::Down = 0
                1 -> MotionEvent.ACTION_UP     // TouchAction::Up = 1
                2 -> MotionEvent.ACTION_MOVE   // TouchAction::Move = 2
                3 -> MotionEvent.ACTION_CANCEL // TouchAction::Cancel = 3
                else -> MotionEvent.ACTION_MOVE
            }

            val event = MotionEvent.obtain(
                now, // downTime
                now, // eventTime
                motionAction,
                x, y,
                0 // metaState
            )

            method.invoke(im, event, 0) // INJECT_INPUT_EVENT_MODE_ASYNC = 0
            lastTouchX = x
            lastTouchY = y
            event.recycle()
            Log.d(TAG, "injectTouch: action=$action x=$x y=$y")
        } catch (e: Exception) {
            Log.e(TAG, "injectTouch failed: ${failure(e)}")
        }
    }

    /**
     * Multi-pointer touch injection (#96): turns per-pointer samples into
     * Android MotionEvents with ACTION_DOWN / ACTION_POINTER_DOWN /
     * ACTION_MOVE / ACTION_POINTER_UP / ACTION_UP / ACTION_CANCEL and all
     * active pointers in PointerProperties/PointerCoords. Single-touch
     * injectTouch() above is unchanged.
     */
    internal fun injectMultiTouch(pointers: List<TouchPointer>) {
        val im = inputManager
        val method = injectMethod
        if (im == null || method == null) {
            Log.w(TAG, "injectMultiTouch: InputManager not available")
            return
        }
        if (pointers.isEmpty()) return
        val frames = multiTouchPlanner.plan(pointers)
        if (frames.isEmpty()) return
        val now = SystemClock.uptimeMillis()
        try {
            for (frame in frames) {
                val count = frame.pointers.size
                if (count == 0) continue
                val action = when (frame.action) {
                    TouchFrameAction.DOWN -> MotionEvent.ACTION_DOWN
                    TouchFrameAction.POINTER_DOWN ->
                        MotionEvent.ACTION_POINTER_DOWN or
                            (frame.actionIndex shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
                    TouchFrameAction.MOVE -> MotionEvent.ACTION_MOVE
                    TouchFrameAction.POINTER_UP ->
                        MotionEvent.ACTION_POINTER_UP or
                            (frame.actionIndex shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
                    TouchFrameAction.UP -> MotionEvent.ACTION_UP
                    TouchFrameAction.CANCEL -> MotionEvent.ACTION_CANCEL
                }
                if (frame.action == TouchFrameAction.DOWN) {
                    multiTouchDownTime = now
                }
                val downTime = if (multiTouchDownTime == 0L) now else multiTouchDownTime
                val properties = Array(count) { i ->
                    MotionEvent.PointerProperties().apply {
                        id = frame.pointers[i].pointerId
                        toolType = MotionEvent.TOOL_TYPE_FINGER
                    }
                }
                val coords = Array(count) { i ->
                    MotionEvent.PointerCoords().apply {
                        x = frame.pointers[i].x
                        y = frame.pointers[i].y
                        pressure = frame.pointers[i].pressure
                        size = 1f
                    }
                }
                val event = MotionEvent.obtain(
                    downTime,
                    now,
                    action,
                    count,
                    properties,
                    coords,
                    0, // metaState
                    0, // buttonState
                    1f, // xPrecision
                    1f, // yPrecision
                    0, // deviceId
                    0, // edgeFlags
                    InputDevice.SOURCE_TOUCHSCREEN,
                    0, // flags
                )
                method.invoke(im, event, 0)
                event.recycle()
                if (frame.action == TouchFrameAction.UP || frame.action == TouchFrameAction.CANCEL) {
                    multiTouchDownTime = 0L
                }
            }
            lastTouchX = frames.last().pointers.last().x
            lastTouchY = frames.last().pointers.last().y
            Log.d(TAG, "injectMultiTouch: pointers=${pointers.size} events=${frames.size}")
        } catch (e: Exception) {
            multiTouchPlanner.reset()
            multiTouchDownTime = 0L
            Log.e(TAG, "injectMultiTouch failed: ${failure(e)}")
        }
    }

    fun injectKey(keycode: Int, action: Int, character: String? = null, modifiers: Int = 0) {
        val im = inputManager
        val method = injectMethod
        if (im == null || method == null) {
            Log.w(TAG, "injectKey: InputManager not available")
            return
        }

        try {
            val repeatCount = keyRepeatTracker.onKeyEvent(keycode, action)
            if (character != null) {
                if (action == 0) injectText(character)
                return
            }
            val now = SystemClock.uptimeMillis()
            val keyAction = when (action) {
                0 -> android.view.KeyEvent.ACTION_DOWN  // KeyAction::Down = 0
                1 -> android.view.KeyEvent.ACTION_UP    // KeyAction::Up = 1
                else -> android.view.KeyEvent.ACTION_UP
            }

            val event = android.view.KeyEvent(
                now, // downTime
                now, // eventTime
                keyAction,
                keycode,
                repeatCount,
                modifiers, // metaState (wire modifier bits)
                0, // deviceId
                0, // scanCode
                0, // flags
                InputDevice.SOURCE_KEYBOARD
            )

            method.invoke(im, event, 0)
            Log.d(TAG, "injectKey: keycode=$keycode action=$action repeat=$repeatCount modifiers=$modifiers")
        } catch (e: Exception) {
            Log.e(TAG, "injectKey failed: ${failure(e)}")
        }
    }

    fun injectText(text: String) {
        if (text.isEmpty() || text.toByteArray(Charsets.UTF_8).size > TEXT_INPUT_MAX_BYTES) {
            Log.w(TAG, "injectText: rejected out-of-bounds text")
            return
        }
        val im = inputManager
        val method = injectMethod
        if (im == null || method == null) {
            Log.w(TAG, "injectText: InputManager not available")
            return
        }

        try {
            val now = SystemClock.uptimeMillis()
            // ACTION_MULTIPLE KEYCODE_UNKNOWN with the Unicode string: focused
            // text widgets insert it through BaseKeyListener.onKeyOther.
            val event = android.view.KeyEvent(now, text, 0, 0)
            method.invoke(im, event, 0)
            Log.d(TAG, "injectText: chars=${text.length}")
        } catch (e: Exception) {
            Log.e(TAG, "injectText failed: ${failure(e)}")
        }
    }

    /**
     * Trusted hardware controls from the authenticated desktop session.
     * Power/volume keys go through the normal key injector; screen-off uses
     * the hidden SurfaceControl display power API (scrcpy's approach) and
     * stay-awake flips Android's stay_on_while_plugged_in via the shell
     * helper. Unsupported OEM/API builds log honestly and do nothing.
     */
    fun applyDeviceControl(action: Int) {
        when (action) {
            DEVICE_CONTROL_SCREEN_OFF -> setDisplayPowerMode(off = true)
            DEVICE_CONTROL_STAY_AWAKE_ON -> setSessionStayAwake(enabled = true, action)
            DEVICE_CONTROL_STAY_AWAKE_OFF -> setSessionStayAwake(enabled = false, action)
            else -> {
                val keycode = deviceControlKeycode(action)
                if (keycode == null) {
                    Log.w(TAG, "device control unsupported action=$action")
                    return
                }
                injectKey(keycode, 0)
                injectKey(keycode, 1)
                Log.d(TAG, "device control key action=$action keycode=$keycode")
            }
        }
    }

    @SuppressLint("PrivateApi")
    private fun setDisplayPowerMode(off: Boolean): Boolean {
        return try {
            val sc = Class.forName("android.view.SurfaceControl")
            val token: IBinder? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                try {
                    sc.getMethod("getInternalDisplayToken").invoke(null) as? IBinder
                } catch (_: ReflectiveOperationException) {
                    sc.getMethod("getPhysicalDisplayToken", Long::class.javaPrimitiveType)
                        .invoke(null, 0L) as? IBinder
                }
            } else {
                sc.getMethod("getBuiltInDisplay", Int::class.javaPrimitiveType)
                    .invoke(null, 0) as? IBinder
            }
            if (token == null) {
                Log.w(TAG, "device control screen-off unsupported: no display token")
                return false
            }
            val mode = if (off) 0 else 2 // POWER_MODE_OFF / POWER_MODE_NORMAL
            sc.getMethod("setDisplayPowerMode", IBinder::class.java, Int::class.javaPrimitiveType)
                .invoke(null, token, mode)
            Log.d(TAG, "device control display power mode=$mode")
            true
        } catch (e: Exception) {
            Log.w(TAG, "device control screen-off unsupported: ${failure(e)}")
            false
        }
    }

    @Synchronized
    private fun setSessionStayAwake(enabled: Boolean, action: Int) {
        if (!stayAwakeSessionActive) {
            stayAwakeOriginal = readStayOnSetting()
            stayAwakeSessionActive = true
            Log.d(TAG, "stay-awake session started original=${stayAwakeOriginal ?: "unknown"}")
        }
        val command = if (enabled) "svc power stayon true" else "svc power stayon false"
        runShell(command, action)
    }

    /** Restore the pre-session stay-awake setting when the app session ends. */
    @Synchronized
    fun restoreStayAwakeAfterSession() {
        if (!stayAwakeSessionActive) return
        stayAwakeSessionActive = false
        val original = stayAwakeOriginal
        stayAwakeOriginal = null
        val value = stayOnRestoreValue(original)
        if (value == null) {
            Log.w(TAG, "stay-awake restore skipped: original state unknown (${original ?: "null"})")
            return
        }
        // `svc power stayon` only accepts one flag at a time; write the exact
        // saved bitmask instead of approximating with `true` (which adds DOCK).
        runShell(
            "settings put global stay_on_while_plugged_in $value",
            -1,
            "stay-awake restore",
        )
    }

    private fun readStayOnSetting(): String? = try {
        val process = ProcessBuilder("sh", "-c", "settings get global stay_on_while_plugged_in")
            .redirectErrorStream(true)
            .start()
        val out = process.inputStream.use { it.readBytes().toString(Charsets.UTF_8).trim() }
        val exit = process.waitFor()
        if (exit == 0 && out.isNotEmpty() && out.all { it.isDigit() }) out else null
    } catch (e: Exception) {
        Log.w(TAG, "stay-awake state read failed: ${failure(e)}")
        null
    }

    private fun runShell(command: String, action: Int, label: String = "device control stay-awake") {
        try {
            val process = ProcessBuilder("sh", "-c", command)
                .redirectErrorStream(true)
                .start()
            process.inputStream.use { it.readBytes() }
            val exit = process.waitFor()
            if (exit == 0) {
                Log.d(TAG, "$label action=$action applied")
            } else {
                Log.w(TAG, "$label unsupported: exit=$exit")
            }
        } catch (e: Exception) {
            Log.w(TAG, "$label unsupported: ${failure(e)}")
        }
    }

    fun injectScroll(hscroll: Float, vscroll: Float) {
        val im = inputManager
        val method = injectMethod
        if (im == null || method == null) {
            Log.w(TAG, "injectScroll: InputManager not available")
            return
        }

        try {
            val now = SystemClock.uptimeMillis()

            // Create a scroll event at screen center
            val x = lastTouchX
            val y = lastTouchY

            // Set scroll axes using PointerCoords
            val coords = MotionEvent.PointerCoords().apply {
                this.x = x
                this.y = y
                this.setAxisValue(MotionEvent.AXIS_HSCROLL, hscroll)
                this.setAxisValue(MotionEvent.AXIS_VSCROLL, vscroll)
            }

            val pointerCoordsArray = arrayOf(coords)
            val pointerProperties = arrayOf(
                MotionEvent.PointerProperties().apply {
                    id = 0
                    toolType = MotionEvent.TOOL_TYPE_MOUSE
                }
            )

            val scrollEvent = MotionEvent.obtain(
                now, // downTime
                now, // eventTime
                MotionEvent.ACTION_SCROLL,
                1, // pointerCount
                pointerProperties,
                pointerCoordsArray,
                0, // metaState
                0, // buttonState
                1f, // xPrecision
                1f, // yPrecision
                0, // deviceId
                0, // edgeFlags
                InputDevice.SOURCE_MOUSE,
                0 // flags
            )

            method.invoke(im, scrollEvent, 0)
            scrollEvent.recycle()
            Log.d(TAG, "injectScroll: hscroll=$hscroll vscroll=$vscroll")
        } catch (e: Exception) {
            Log.e(TAG, "injectScroll failed: ${failure(e)}")
        }
    }

    private fun failure(e: Exception): String {
        val cause = (e as? java.lang.reflect.InvocationTargetException)?.targetException ?: e
        return "${cause.javaClass.simpleName}: ${cause.message}"
    }
}
