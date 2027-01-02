package io.github.niklas970.borderust

/** What changed in a text field: first delete so many letters, then write. */
data class Edit(val deletes: Int, val text: String)

/**
 * The keyboard of a phone changes whole words instead of pressing keys. This
 * finds the fewest keys that do the same at the end of a text.
 */
fun edit(before: String, after: String): Edit {
    var same = before.commonPrefixWith(after).length
    // Half of an emoji is nothing.
    if (same > 0 && before[same - 1].isHighSurrogate()) same--
    val gone = before.substring(same)
    return Edit(gone.codePointCount(0, gone.length), after.substring(same))
}

/** Linux key codes, which Borderust uses between all computers. */
object Keys {
    const val ESCAPE = 1
    const val BACKSPACE = 14
    const val TAB = 15
    const val CONTROL = 29
    const val ALT = 56
    const val HOME = 102
    const val UP = 103
    const val LEFT = 105
    const val RIGHT = 106
    const val END = 107
    const val DOWN = 108
    const val DELETE = 111
    const val SUPER = 125
}
