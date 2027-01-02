package io.github.niklas970.borderust

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import java.util.Locale

enum class Layout(val key: String) { German("german"), English("english") }

/** What the user has chosen on this phone. */
class Settings(context: Context) {
    private val saved = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    var speed by mutableFloatStateOf(saved.getFloat("speed", 1f))
        private set
    var reverse by mutableStateOf(saved.getBoolean("reverse", false))
        private set
    var background by mutableStateOf(saved.getBoolean("background", false))
        private set
    var layout by mutableStateOf(
        Layout.entries.find { it.key == saved.getString("layout", null) }
            ?: if (isGerman()) Layout.German else Layout.English,
    )
        private set

    fun changeSpeed(value: Float) {
        speed = value
        saved.edit { putFloat("speed", value) }
    }

    fun changeReverse(value: Boolean) {
        reverse = value
        saved.edit { putBoolean("reverse", value) }
    }

    fun changeBackground(value: Boolean) {
        background = value
        saved.edit { putBoolean("background", value) }
    }

    fun changeLayout(value: Layout) {
        layout = value
        saved.edit { putString("layout", value.key) }
    }
}

fun isGerman() = Locale.getDefault().language == "de"
