package io.github.niklas970.borderust

import android.app.Application

class App : Application() {
    val settings by lazy { Settings(this) }
    val link by lazy { Link(this, settings) }
}
