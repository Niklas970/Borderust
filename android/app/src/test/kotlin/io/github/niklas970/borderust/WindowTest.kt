package io.github.niklas970.borderust

import android.graphics.Bitmap
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "de-w411dp-h840dp-night-xxhdpi")
class WindowTest {
    @get:Rule
    val window = createComposeRule()

    private val done = mutableListOf<Any>()

    private val actions = object : Actions {
        override fun pair(address: String?) { done += "pair $address" }
        override fun answer(same: Boolean) { done += "answer $same" }
        override fun goBack() { done += "back" }
        override fun openPad(id: String) { done += "pad $id" }
        override fun chooseFiles(id: String) { done += "files $id" }
        override fun writeText(id: String) { done += "text $id" }
        override fun fetch(id: String) { done += "fetch $id" }
        override fun remove(id: String) { done += "remove $id" }
        override fun cancelTransfer(id: String) { done += "cancel $id" }
        override fun openSettings() { done += "settings" }
    }

    private val hands = object : Hands {
        override fun act(gesture: Gesture) { done += gesture }
        override fun type(text: String, held: Collection<Int>) { done += "$text $held" }
        override fun press(key: Int, held: Collection<Int>) { done += "$key $held" }
    }

    private val settings get() = Settings(RuntimeEnvironment.getApplication())

    private fun show(content: @Composable () -> Unit) = window.setContent {
        BorderustTheme { Surface(color = colors.background) { content() } }
    }

    private fun show(stage: Stage, vararg computers: Computer) =
        show { Home(State(stage, computers.toList()), actions) }

    private fun tap(text: String) = window.onNodeWithText(text).performClick()

    private val pc = Computer("a", "wohnzimmer", linked = true)

    @Test
    fun `the code can be confirmed`() {
        show(Stage.CompareCode("wohnzimmer", "002 754"))
        window.onNodeWithText("002 754").assertIsDisplayed()
        tap("Ja, derselbe")
        tap("Nein, abbrechen")
        assertEquals(listOf<Any>("answer true", "answer false"), done)
    }

    @Test
    fun `an address can be typed`() {
        show(Stage.Searching)
        window.onNodeWithText("192.168.1.20").performTextInput("10.0.0.2")
        tap("Verbinden")
        assertEquals(listOf<Any>("pair 10.0.0.2"), done)
    }

    @Test
    fun `every button belongs to its computer`() {
        show(Stage.Sharing, pc)
        for (name in listOf("Touchpad und Tastatur", "Dateien senden", "Text senden", "Zwischenablage holen")) tap(name)
        assertEquals(listOf<Any>("pad a", "files a", "text a", "fetch a"), done)
        done.clear()
        tap("Entfernen")
        tap("Behalten")
        assertEquals(emptyList<Any>(), done)
    }

    @Test
    fun `a computer that is away offers nothing`() {
        show(Stage.Sharing, pc.copy(linked = false))
        window.onNodeWithText("Warte auf wohnzimmer").assertIsDisplayed()
        window.onNodeWithText("Dateien senden").assertDoesNotExist()
    }

    @Test
    fun `the touchpad clicks and the keyboard types`() {
        show { Pad(pc, true, settings, hands) {} }
        window.onNodeWithTag("pad").performTouchInput { click() }
        val click = listOf(true, false).map { Gesture.Press(MouseButton.Left, it) }
        assertEquals(click, done)
        done.clear()
        window.onNodeWithContentDescription("Rechte Maustaste").performTouchInput { click() }
        assertEquals(listOf(true, false).map { Gesture.Press(MouseButton.Right, it) }, done)
        done.clear()
        tap("Strg")
        window.onNodeWithTag("typing").performTextInput("c")
        window.onNodeWithTag("typing").performTextInput("d")
        window.onNodeWithText("Entf").performScrollTo().performClick()
        assertEquals(listOf<Any>("c [29]", "d []", "111 []"), done)
    }

    private fun picture(name: String, content: @Composable () -> Unit) {
        val folder = System.getenv("BORDERUST_PICTURES")
        assumeTrue("only on demand", folder != null)
        show(content)
        val picture = window.onRoot().captureToImage().asAndroidBitmap()
        File(folder, "$name.png").outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test
    fun `picture alone`() = picture("phone-alone") { Home(State(Stage.Alone), actions) }

    @Test
    fun `picture searching`() = picture("phone-search") { Home(State(Stage.Searching), actions) }

    @Test
    fun `picture code`() = picture("phone-code") {
        Home(State(Stage.CompareCode("wohnzimmer", "002 754")), actions)
    }

    @Test
    fun `picture home`() = picture("phone-home") {
        val sending = Transfer(true, 412_000_000, 1_630_000_000)
        val laptop = Computer("b", "laptop")
        Home(State(Stage.Sharing, listOf(pc.copy(transfer = sending), laptop)), actions)
    }

    @Test
    fun `picture touchpad`() = picture("phone-pad") { Pad(pc, true, settings, hands) {} }

    @Test
    fun `picture settings`() = picture("phone-settings") { SettingsPage(settings, {}) {} }

    @Test
    @Config(qualifiers = "+notnight")
    fun `picture light`() = picture("phone-light") { Home(State(Stage.Sharing, listOf(pc)), actions) }

    @Test
    @Config(qualifiers = "+w840dp-h411dp-land")
    fun `picture wide`() = picture("phone-wide") { Pad(pc, true, settings, hands) {} }
}
