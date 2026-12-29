package com.openmirror.server

internal enum class TouchFrameAction {
    DOWN,
    POINTER_DOWN,
    MOVE,
    POINTER_UP,
    UP,
    CANCEL,
}

/** One Android MotionEvent-ready snapshot of all active pointers. */
internal data class TouchFrame(
    val action: TouchFrameAction,
    val actionIndex: Int,
    val pointers: List<TouchPointer>,
)

/**
 * Pure-JVM multi-pointer state machine: turns per-pointer TouchAction events
 * (0=Down, 1=Up, 2=Move, 3=Cancel) into the single-action MotionEvent sequence
 * Android expects (ACTION_DOWN, ACTION_POINTER_DOWN, ACTION_MOVE,
 * ACTION_POINTER_UP, ACTION_UP, ACTION_CANCEL).
 */
internal class MultiTouchPlanner {
    private val active = LinkedHashMap<Int, TouchPointer>()

    fun plan(pointers: List<TouchPointer>): List<TouchFrame> {
        val frames = mutableListOf<TouchFrame>()
        var movesPending = false

        fun emit(action: TouchFrameAction, index: Int = 0) {
            frames += TouchFrame(action, index, active.values.toList())
        }

        fun flushMoves() {
            if (movesPending && active.isNotEmpty()) emit(TouchFrameAction.MOVE)
            movesPending = false
        }

        for (p in pointers) {
            when (p.action) {
                0 -> { // Down
                    if (active.containsKey(p.pointerId)) {
                        active[p.pointerId] = p
                        movesPending = true
                    } else {
                        flushMoves()
                        val wasEmpty = active.isEmpty()
                        active[p.pointerId] = p
                        if (wasEmpty) {
                            emit(TouchFrameAction.DOWN)
                        } else {
                            emit(
                                TouchFrameAction.POINTER_DOWN,
                                active.keys.indexOf(p.pointerId),
                            )
                        }
                    }
                }
                1 -> { // Up
                    val idx = active.keys.indexOf(p.pointerId)
                    if (idx < 0) continue
                    flushMoves()
                    active[p.pointerId] = p
                    if (active.size == 1) {
                        emit(TouchFrameAction.UP)
                        active.clear()
                    } else {
                        emit(TouchFrameAction.POINTER_UP, idx)
                        active.remove(p.pointerId)
                    }
                }
                2 -> { // Move
                    if (active.containsKey(p.pointerId)) {
                        active[p.pointerId] = p
                        movesPending = true
                    }
                }
                3 -> { // Cancel
                    flushMoves()
                    for (q in pointers) active[q.pointerId] = q
                    if (active.isNotEmpty()) emit(TouchFrameAction.CANCEL)
                    active.clear()
                    movesPending = false
                    break
                }
            }
        }
        flushMoves()
        return frames
    }

    fun reset() = active.clear()
}
