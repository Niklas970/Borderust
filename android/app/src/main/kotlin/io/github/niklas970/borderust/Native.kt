package io.github.niklas970.borderust

/** The part in Rust, see crates/mobile. Both sides speak JSON. */
object Native {
    init {
        System.loadLibrary("borderust_mobile")
    }

    /** Says what went wrong, if something did. */
    external fun start(setup: String): String?

    external fun stop()

    external fun send(command: String)

    /** Waits a moment for news. */
    external fun next(): String?
}
