package io.github.niklas970.borderust

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TouchTest {
    private var reverse = false
    private val touch = Touch({ 1f }, { reverse })
    private var now = 1000L

    private fun fingers(vararg places: Pair<Float, Float>) =
        places.mapIndexed { id, (x, y) -> Finger(id.toLong(), x, y) }

    private fun after(time: Long, vararg places: Pair<Float, Float>): List<Gesture> {
        now += time
        return touch.update(fingers(*places), now)
    }

    private fun press(button: MouseButton, down: Boolean) = Gesture.Press(button, down)

    private fun click(button: MouseButton) = listOf(press(button, true), press(button, false))

    @Test
    fun `a short touch is a click`() {
        assertEquals(emptyList<Gesture>(), after(0, 50f to 50f))
        assertEquals(emptyList<Gesture>(), after(20, 52f to 51f))
        assertEquals(click(MouseButton.Left), after(60))
    }

    @Test
    fun `a long touch is nothing`() {
        after(0, 50f to 50f)
        assertEquals(emptyList<Gesture>(), after(900))
    }

    @Test
    fun `two fingers click on the right and three in the middle`() {
        after(0, 50f to 50f)
        after(10, 50f to 50f, 90f to 50f)
        after(40, 50f to 50f)
        assertEquals(click(MouseButton.Right), after(10))
        after(900, 10f to 50f, 50f to 50f, 90f to 50f)
        assertEquals(click(MouseButton.Middle), after(50))
    }

    @Test
    fun `slow movements are exact and fast ones go far`() {
        after(0, 0f to 0f)
        after(100, 10f to 0f)
        val slow = after(1000, 20f to 0f).single() as Gesture.Move
        assertEquals(10f, slow.x, 0.2f)
        val fast = after(5, 30f to 0f).single() as Gesture.Move
        assertTrue(fast.x > 2 * slow.x)
        // That was no tap.
        assertEquals(emptyList<Gesture>(), after(5))
    }

    @Test
    fun `tap and hold drags`() {
        after(0, 50f to 50f)
        after(50)
        assertEquals(listOf(press(MouseButton.Left, true)), after(80, 50f to 50f))
        assertTrue(after(300, 90f to 50f).single() is Gesture.Move)
        assertEquals(listOf(press(MouseButton.Left, false)), after(300))
    }

    @Test
    fun `two taps are two clicks`() {
        after(0, 50f to 50f)
        assertEquals(click(MouseButton.Left), after(50))
        assertEquals(click(MouseButton.Left), after(80, 50f to 50f) + after(50))
    }

    @Test
    fun `nothing stays pressed when the touchpad closes`() {
        after(0, 50f to 50f)
        after(50)
        after(80, 50f to 50f)
        assertEquals(listOf(press(MouseButton.Left, false)), touch.cancel())
        assertEquals(emptyList<Gesture>(), touch.cancel())
    }

    @Test
    fun `the page follows two fingers`() {
        for ((wish, sign) in listOf(false to -1, true to 1)) {
            reverse = wish
            after(900, 50f to 50f, 90f to 50f)
            val scrolls = (1..26).flatMap { after(10, 50f to 50f + it, 90f to 50f + it) }
            val sum = scrolls.sumOf { (it as Gesture.Scroll).y }
            // The first bit could still have been a tap.
            assertTrue("$sum", sign * sum in 80..120)
            // The last finger does not move the mouse.
            after(10, 50f to 76f)
            assertEquals(emptyList<Gesture>(), after(10, 80f to 76f))
            after(10)
        }
    }
}
