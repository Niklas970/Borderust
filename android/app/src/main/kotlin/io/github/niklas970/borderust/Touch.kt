package io.github.niklas970.borderust

import kotlin.math.abs
import kotlin.math.hypot

/** What the fingers on the touchpad mean for the mouse. */
sealed interface Gesture {
    data class Move(val x: Float, val y: Float) : Gesture
    data class Press(val button: MouseButton, val down: Boolean) : Gesture
    /** In 1/120 of a notch, positive to the right and down. */
    data class Scroll(val x: Int, val y: Int) : Gesture
}

enum class MouseButton { Left, Right, Middle }

data class Finger(val id: Long, val x: Float, val y: Float)

/**
 * Recognizes gestures. Lengths are in dp and times in milliseconds, so it works
 * the same on every screen.
 */
class Touch(private val speed: () -> Float, private val reverse: () -> Boolean) {
    private var fingers = emptyList<Finger>()
    private var started = 0L
    private var last = 0L
    /** The most fingers since the first one came down. */
    private var most = 0
    /** How far they went in total. */
    private var path = 0f
    private var tapped: Long? = null
    private var drags = false
    private var restX = 0f
    private var restY = 0f

    /** All fingers that are down at the time [now]. */
    fun update(all: List<Finger>, now: Long): List<Gesture> {
        val before = fingers
        fingers = all
        val gestures = mutableListOf<Gesture>()
        if (before.isEmpty() && all.isNotEmpty()) {
            started = now
            path = 0f
            most = 0
            restX = 0f
            restY = 0f
            // A tap right before means that something is to be dragged.
            if (tapped?.let { now - it < AGAIN } == true) {
                drags = true
                gestures += Gesture.Press(MouseButton.Left, true)
            }
            tapped = null
        }
        most = maxOf(most, all.size)
        // A finger that came or went would look like a jump.
        val same = before.map(Finger::id).toSet() == all.map(Finger::id).toSet()
        if (same && all.isNotEmpty()) {
            val x = all.middle(Finger::x) - before.middle(Finger::x)
            val y = all.middle(Finger::y) - before.middle(Finger::y)
            path += hypot(x, y)
            // A tap is never perfectly still.
            if (path > STILL || drags) {
                gestures += moved(x, y, now - last)
            }
        }
        last = now
        if (all.isEmpty() && before.isNotEmpty()) {
            gestures += lifted(now)
        }
        return gestures
    }

    /** Lets go of everything, because nobody will tell about the fingers. */
    fun cancel(): List<Gesture> {
        fingers = emptyList()
        tapped = null
        if (!drags) return emptyList()
        drags = false
        return listOf(Gesture.Press(MouseButton.Left, false))
    }

    private fun moved(x: Float, y: Float, time: Long): List<Gesture> {
        if (fingers.size == 1) {
            // After scrolling, the last finger must not move the mouse.
            if (most > 1) return emptyList()
            // Slow movements are exact, fast ones go far.
            val pace = hypot(x, y) / time.coerceAtLeast(1)
            val factor = speed() * (1f + pace.coerceAtMost(FAST))
            return listOf(Gesture.Move(x * factor, y * factor))
        }
        if (fingers.size != 2) return emptyList()
        // The page follows the fingers.
        val sign = if (reverse()) 1 else -1
        restX += sign * x * NOTCH / NOTCH_LENGTH
        restY += sign * y * NOTCH / NOTCH_LENGTH
        val scroll = Gesture.Scroll(restX.toInt(), restY.toInt())
        restX -= scroll.x
        restY -= scroll.y
        return if (scroll.x == 0 && scroll.y == 0) emptyList() else listOf(scroll)
    }

    private fun lifted(now: Long): List<Gesture> {
        val isTap = now - started < TAP && abs(path) <= STILL
        if (drags) {
            drags = false
            val released = Gesture.Press(MouseButton.Left, false)
            // Two quick taps are two clicks. A third one may follow.
            if (isTap) tapped = now
            return listOf(released)
        }
        if (!isTap) return emptyList()
        val button = when (most) {
            1 -> MouseButton.Left
            2 -> MouseButton.Right
            3 -> MouseButton.Middle
            else -> return emptyList()
        }
        if (button == MouseButton.Left) tapped = now
        return listOf(Gesture.Press(button, true), Gesture.Press(button, false))
    }

    private fun List<Finger>.middle(part: (Finger) -> Float) = sumOf { part(it).toDouble() }.toFloat() / size

    private companion object {
        const val TAP = 220L
        const val AGAIN = 220L
        const val STILL = 6f
        /** From this pace on, in dp per millisecond, it gets no faster. */
        const val FAST = 2.5f
        const val NOTCH = 120
        /** The fingers move so far for one notch. */
        const val NOTCH_LENGTH = 26f
    }
}
