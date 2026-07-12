package com.openmirror.server

import android.os.SystemClock
import android.util.Log
import android.view.InputDevice
import android.view.InputEvent
import android.view.MotionEvent

/**
 * Injects input events using InputManager.injectInputEvent() via reflection.
 * Requires INJECT_EVENTS permission (signature-level) or root.
 * Falls back gracefully if injection fails.
 */
object InputInjector {

    private const val TAG = "OpenMirrorInput"
    private var inputManager: Any? = null
    private var injectMethod: java.lang.reflect.Method? = null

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
            event.recycle()
            Log.d(TAG, "injectTouch: action=$action x=$x y=$y")
        } catch (e: Exception) {
            Log.e(TAG, "injectTouch failed: ${e.message}")
        }
    }

    fun injectKey(keycode: Int, action: Int) {
        val im = inputManager
        val method = injectMethod
        if (im == null || method == null) {
            Log.w(TAG, "injectKey: InputManager not available")
            return
        }

        try {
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
                0, // repeat
                0, // metaState
                InputDevice.SOURCE_KEYBOARD,
                0, // flags
                0  // scanCode
            )

            method.invoke(im, event, 0)
            Log.d(TAG, "injectKey: keycode=$keycode action=$action")
        } catch (e: Exception) {
            Log.e(TAG, "injectKey failed: ${e.message}")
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
            val x = 540f
            val y = 1200f

            val event = MotionEvent.obtain(
                now, // downTime
                now, // eventTime
                MotionEvent.ACTION_SCROLL,
                x, y,
                0 // metaState
            )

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
                pointerCoordsArray,
                pointerProperties,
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
            Log.e(TAG, "injectScroll failed: ${e.message}")
        }
    }
}
