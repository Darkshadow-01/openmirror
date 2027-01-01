package com.openmirror.app

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.Context
import android.content.Intent
import android.graphics.Path
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Toast
import com.openmirror.protocol.ControlEvent
import com.openmirror.protocol.NavAction
import com.openmirror.protocol.TouchAction
import kotlin.math.hypot

/** Forwards control injection to the currently bound Accessibility service, if any. */
object ControlAccessibilityBridge : ControlInjector {
    @Volatile
    var service: ControlAccessibilityService? = null

    private val mainHandler = Handler(Looper.getMainLooper())
    @Volatile
    private var rotationController: RotationController? = null
    private var restoreRetryRunnable: Runnable? = null
    private val restoreRetry = RotationRestoreRetry(
        restore = { rotationController?.restoreAutoRotate() ?: true },
        schedule = { delayMs, action ->
            val runnable = Runnable {
                restoreRetryRunnable = null
                action()
            }
            restoreRetryRunnable = runnable
            mainHandler.postDelayed(runnable, delayMs)
        },
        cancel = {
            restoreRetryRunnable?.let { mainHandler.removeCallbacks(it) }
            restoreRetryRunnable = null
        },
    )

    override fun inject(event: ControlEvent) {
        service?.inject(event)
    }

    override fun cancel() {
        service?.cancelActiveGesture()
    }

    fun rotationController(context: Context): RotationController {
        rotationController?.let { return it }
        return synchronized(this) {
            rotationController ?: RotationController(
                AndroidRotationSettings(context.applicationContext),
            ).also { rotationController = it }
        }
    }

    fun onRotationApplied() {
        restoreRetry.clearPending()
    }

    fun restoreRotation() {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            restoreRetry.attempt()
        } else {
            mainHandler.post { restoreRetry.attempt() }
        }
    }

    fun retryPendingRestore() {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            restoreRetry.retryIfPending()
        } else {
            mainHandler.post { restoreRetry.retryIfPending() }
        }
    }
}

// Android Accessibility injection: gestures for touch/scroll, global actions for nav,
// AudioManager for volume, and focused-node text editing for keyboard input.
class ControlAccessibilityService : AccessibilityService() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var activeTouch: ActiveTouch? = null

    private class ActiveTouch(
        val pointerId: Int,
        var lastX: Float,
        var lastY: Float,
        var stroke: GestureDescription.StrokeDescription? = null,
        var inFlight: Boolean = false,
        val pendingMoves: ArrayDeque<Pair<Float, Float>> = ArrayDeque(),
        var upPoint: Pair<Float, Float>? = null,
        var finished: Boolean = false,
    )

    override fun onServiceConnected() {
        super.onServiceConnected()
        ControlAccessibilityBridge.service = this
        ControlAccessibilityBridge.retryPendingRestore()
    }

    override fun onUnbind(intent: Intent?): Boolean {
        ControlAccessibilityBridge.restoreRotation()
        cancelActiveGesture()
        if (ControlAccessibilityBridge.service === this) {
            ControlAccessibilityBridge.service = null
        }
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        ControlAccessibilityBridge.restoreRotation()
        cancelActiveGesture()
        if (ControlAccessibilityBridge.service === this) {
            ControlAccessibilityBridge.service = null
        }
        super.onDestroy()
    }

    override fun onInterrupt() {
        cancelActiveGesture()
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) = Unit

    fun inject(event: ControlEvent) {
        mainHandler.post {
            when (event) {
                is ControlEvent.Touch -> handleTouch(event)
                is ControlEvent.Scroll -> handleScroll(event)
                is ControlEvent.Key -> handleKey(event)
                is ControlEvent.Nav -> handleNav(event.action)
                ControlEvent.VolumeUp -> adjustVolume(AudioManager.ADJUST_RAISE)
                ControlEvent.VolumeDown -> adjustVolume(AudioManager.ADJUST_LOWER)
                is ControlEvent.Rotate -> {
                    val result = ControlAccessibilityBridge.rotationController(applicationContext)
                        .rotateClockwise(event.degrees)
                    if (result is RotationResult.Applied) {
                        ControlAccessibilityBridge.onRotationApplied()
                    }
                    rotationErrorMessage(result)?.let { message ->
                        Toast.makeText(applicationContext, message, Toast.LENGTH_SHORT).show()
                    }
                }
            }
        }
    }

    private fun rotationErrorMessage(result: RotationResult): String? = when (result) {
        is RotationResult.Applied -> null
        is RotationResult.NotPermitted ->
            "Allow Modify system settings in OpenMirror to use Rotate."
        is RotationResult.WriteFailed -> "Could not change the rotation setting."
        is RotationResult.InvalidDegrees -> "Unsupported rotation request."
    }

    fun cancelActiveGesture() {
        mainHandler.post {
            val state = activeTouch ?: return@post
            if (state.finished) return@post
            state.pendingMoves.clear()
            state.upPoint = state.lastX to state.lastY
            state.finished = true
            if (!state.inFlight) {
                pumpTouch(state)
            }
        }
    }

    private fun handleTouch(event: ControlEvent.Touch) {
        val touch = event.event
        val (px, py) = toPixel(touch.x, touch.y)
        when (touch.action) {
            TouchAction.DOWN -> {
                activeTouch?.let { old ->
                    if (!old.finished) {
                        old.pendingMoves.clear()
                        old.upPoint = old.lastX to old.lastY
                        old.finished = true
                        if (!old.inFlight) pumpTouch(old)
                    }
                }
                val state = ActiveTouch(touch.pointerId, px, py)
                activeTouch = state
                val path = segmentPath(px, py, px, py)
                val stroke = GestureDescription.StrokeDescription(path, 0L, 1L, true)
                dispatchTouch(state, stroke, final = false)
            }
            TouchAction.MOVE -> {
                val state = activeTouch ?: return
                if (state.pointerId != touch.pointerId || state.finished) return
                state.pendingMoves.addLast(px to py)
                pumpTouch(state)
            }
            TouchAction.UP -> {
                val state = activeTouch ?: return
                if (state.pointerId != touch.pointerId) return
                state.upPoint = px to py
                state.finished = true
                pumpTouch(state)
            }
            TouchAction.CANCEL -> {
                val state = activeTouch ?: return
                if (state.pointerId != touch.pointerId) return
                state.pendingMoves.clear()
                state.upPoint = state.lastX to state.lastY
                state.finished = true
                pumpTouch(state)
            }
        }
    }

    private fun pumpTouch(state: ActiveTouch) {
        if (state.inFlight) return
        val stroke = state.stroke
        if (stroke == null) {
            if (state.finished && activeTouch === state) activeTouch = null
            return
        }
        if (state.pendingMoves.isNotEmpty()) {
            val (x, y) = state.pendingMoves.removeFirst()
            val path = segmentPath(state.lastX, state.lastY, x, y)
            val next = stroke.continueStroke(path, 0L, 16L, true)
            state.lastX = x
            state.lastY = y
            dispatchTouch(state, next, final = false)
            return
        }
        val up = state.upPoint
        if (up != null) {
            val (x, y) = up
            state.upPoint = null
            val path = segmentPath(state.lastX, state.lastY, x, y)
            val next = stroke.continueStroke(path, 0L, 16L, false)
            state.lastX = x
            state.lastY = y
            dispatchTouch(state, next, final = true)
        }
    }

    private fun dispatchTouch(
        state: ActiveTouch,
        stroke: GestureDescription.StrokeDescription,
        final: Boolean,
    ) {
        state.stroke = stroke
        state.inFlight = true
        val gesture = GestureDescription.Builder().addStroke(stroke).build()
        val callback = object : GestureResultCallback() {
            override fun onCompleted(gestureDescription: GestureDescription?) {
                finishDispatch(state, final)
            }

            override fun onCancelled(gestureDescription: GestureDescription?) {
                finishDispatch(state, final)
            }
        }
        val accepted = runCatching { dispatchGesture(gesture, callback, mainHandler) }.getOrDefault(false)
        if (!accepted) {
            state.inFlight = false
            if (activeTouch === state) activeTouch = null
        }
    }

    private fun finishDispatch(state: ActiveTouch, final: Boolean) {
        state.inFlight = false
        if (final || (state.finished && state.pendingMoves.isEmpty() && state.upPoint == null)) {
            if (activeTouch === state) activeTouch = null
            return
        }
        pumpTouch(state)
    }

    private fun handleScroll(event: ControlEvent.Scroll) {
        val scroll = event.event
        val (width, height) = screenSize()
        val startX = scroll.x.coerceIn(0f, 1f) * (width - 1f).coerceAtLeast(1f)
        val startY = scroll.y.coerceIn(0f, 1f) * (height - 1f).coerceAtLeast(1f)
        val endX = (scroll.x + scroll.dx).coerceIn(0f, 1f) * (width - 1f).coerceAtLeast(1f)
        val endY = (scroll.y + scroll.dy).coerceIn(0f, 1f) * (height - 1f).coerceAtLeast(1f)
        if (hypot(endX - startX, endY - startY) < 1f) return
        val path = Path().apply {
            moveTo(startX, startY)
            lineTo(endX, endY)
        }
        val stroke = GestureDescription.StrokeDescription(path, 0L, 120L)
        val gesture = GestureDescription.Builder().addStroke(stroke).build()
        runCatching { dispatchGesture(gesture, null, null) }
    }

    private fun handleNav(action: NavAction) {
        when (action) {
            NavAction.HOME -> performGlobalAction(GLOBAL_ACTION_HOME)
            NavAction.BACK -> performGlobalAction(GLOBAL_ACTION_BACK)
            NavAction.RECENTS -> performGlobalAction(GLOBAL_ACTION_RECENTS)
            NavAction.NOTIFICATIONS -> performGlobalAction(GLOBAL_ACTION_NOTIFICATIONS)
            NavAction.QUICK_SETTINGS -> {
                if (Build.VERSION.SDK_INT >= 31) {
                    performGlobalAction(GLOBAL_ACTION_QUICK_SETTINGS)
                } else {
                    // Older Android exposes only the notification shade action; one swipe is best effort.
                    val (width, height) = screenSize()
                    val path = Path().apply {
                        moveTo(width / 2f, 1f)
                        lineTo(width / 2f, height * 0.7f)
                    }
                    val stroke = GestureDescription.StrokeDescription(path, 0L, 250L)
                    val gesture = GestureDescription.Builder().addStroke(stroke).build()
                    runCatching { dispatchGesture(gesture, null, null) }
                }
            }
            NavAction.LOCK -> {
                if (Build.VERSION.SDK_INT >= 28) {
                    performGlobalAction(GLOBAL_ACTION_LOCK_SCREEN)
                }
            }
        }
    }

    private fun adjustVolume(direction: Int) {
        val audio = getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return
        runCatching {
            audio.adjustStreamVolume(
                AudioManager.STREAM_MUSIC,
                direction,
                AudioManager.FLAG_SHOW_UI,
            )
        }
    }

    private fun handleKey(event: ControlEvent.Key) {
        val node = findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
            ?: findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY)
            ?: return
        val editable = if (node.isEditable) {
            val text = node.text?.toString().orEmpty()
            val start = node.textSelectionStart.takeIf { it >= 0 } ?: text.length
            val end = node.textSelectionEnd.takeIf { it >= 0 } ?: start
            EditableTextState(text, start, end)
        } else {
            null
        }
        val imeEnterAvailable = Build.VERSION.SDK_INT >= 30 &&
            node.actionList.any {
                it.id == AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id
            }
        when (
            val plan = KeyInjectionPlanner.plan(
                event.event,
                editable,
                imeEnterAvailable,
            )
        ) {
            KeyInjectionPlan.Ignore -> Unit
            KeyInjectionPlan.ImeEnter -> {
                if (Build.VERSION.SDK_INT >= 30) {
                    val imeEnter = AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER
                    node.performAction(imeEnter.id)
                }
            }
            is KeyInjectionPlan.SetText -> {
                val args = Bundle().apply {
                    putCharSequence(
                        AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,
                        plan.text,
                    )
                }
                if (node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) {
                    setSelection(node, plan.selectionStart, plan.selectionEnd)
                }
            }
            is KeyInjectionPlan.SetSelection -> setSelection(node, plan.start, plan.end)
            is KeyInjectionPlan.PerformNodeAction -> performNodeAction(node, plan.action)
        }
    }

    private fun setSelection(node: AccessibilityNodeInfo, start: Int, end: Int) {
        val args = Bundle().apply {
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, start)
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, end)
        }
        node.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, args)
    }

    private fun performNodeAction(node: AccessibilityNodeInfo, action: NodeAction) {
        val actionId = when (action) {
            NodeAction.COPY -> AccessibilityNodeInfo.ACTION_COPY
            NodeAction.CUT -> AccessibilityNodeInfo.ACTION_CUT
            NodeAction.PASTE -> AccessibilityNodeInfo.ACTION_PASTE
            NodeAction.SCROLL_FORWARD -> AccessibilityNodeInfo.ACTION_SCROLL_FORWARD
            NodeAction.SCROLL_BACKWARD -> AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
            NodeAction.SCROLL_LEFT -> {
                if (Build.VERSION.SDK_INT < 23) return
                AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_LEFT.id
            }
            NodeAction.SCROLL_RIGHT -> {
                if (Build.VERSION.SDK_INT < 23) return
                AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_RIGHT.id
            }
        }
        node.performAction(actionId)
    }

    private fun screenSize(): Pair<Float, Float> {
        val metrics = resources.displayMetrics
        return metrics.widthPixels.toFloat().coerceAtLeast(1f) to
            metrics.heightPixels.toFloat().coerceAtLeast(1f)
    }

    private fun toPixel(x: Float, y: Float): Pair<Float, Float> {
        val (width, height) = screenSize()
        return (x.coerceIn(0f, 1f) * (width - 1f)) to
            (y.coerceIn(0f, 1f) * (height - 1f))
    }

    private fun segmentPath(fromX: Float, fromY: Float, toX: Float, toY: Float): Path {
        val endX = if (fromX == toX && fromY == toY) fromX + 0.01f else toX
        val endY = if (fromX == toX && fromY == toY) fromY + 0.01f else toY
        return Path().apply {
            moveTo(fromX.coerceAtLeast(0f), fromY.coerceAtLeast(0f))
            lineTo(endX.coerceAtLeast(0f), endY.coerceAtLeast(0f))
        }
    }
}
