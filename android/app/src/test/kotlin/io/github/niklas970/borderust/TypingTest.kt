package io.github.niklas970.borderust

import org.junit.Assert.assertEquals
import org.junit.Test

class TypingTest {
    @Test
    fun `only what changed is typed`() {
        assertEquals(Edit(0, "a"), edit("   ", "   a"))
        assertEquals(Edit(1, ""), edit("   ", "  "))
        assertEquals(Edit(0, "llo"), edit("  he", "  hello"))
        // The keyboard has corrected the word.
        assertEquals(Edit(2, "ie "), edit("  dei", "  die "))
    }

    @Test
    fun `an emoji is one letter`() {
        assertEquals(Edit(1, ""), edit("a😀", "a"))
        assertEquals(Edit(1, "😁"), edit("a😀", "a😁"))
    }
}
