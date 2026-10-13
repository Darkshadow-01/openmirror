package com.openmirror.companion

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

    private const val TAG = "OpenMirrorCompanionInput"
    private var inputManager: Any? = null
    private var injectMethod: java.lang.reflect.Method? = null
    private var lastTouchX = 540f
    private var lastTouchY = 1200f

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
                0 -> MotionEvent.ACTION_DOWN
                1 -> MotionEvent.ACTION_UP
                2 -> MotionEvent.ACTION_MOVE
                3 -> MotionEvent.ACTION_CANCEL
                else -> MotionEvent.ACTION_MOVE
            }

            val event = MotionEvent.obtain(now, now, motionAction, x, y, 0)

            method.invoke(im, event, 0)
            lastTouchX = x
            lastTouchY = y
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
                0 -> android.view.KeyEvent.ACTION_DOWN
                1 -> android.view.KeyEvent.ACTION_UP
                else -> android.view.KeyEvent.ACTION_UP
            }

            val event = android.view.KeyEvent(
                now, now, keyAction, keycode, 0, 0,
                InputDevice.SOURCE_KEYBOARD, 0, 0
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
            val x = lastTouchX
            val y = lastTouchY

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
                now, now, MotionEvent.ACTION_SCROLL,
                1, pointerProperties, pointerCoordsArray,
                0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0
            )

            method.invoke(im, scrollEvent, 0)
            scrollEvent.recycle()
            Log.d(TAG, "injectScroll: hscroll=$hscroll vscroll=$vscroll")
        } catch (e: Exception) {
            Log.e(TAG, "injectScroll failed: ${e.message}")
        }
    }
}
