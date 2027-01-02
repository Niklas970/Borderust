package io.github.niklas970.borderust

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateSetOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp

/** What the touchpad and the keyboard do on the computer. */
interface Hands {
    fun act(gesture: Gesture)
    fun type(text: String, held: Collection<Int>)
    fun press(key: Int, held: Collection<Int>)
}

@Composable
fun Pad(computer: Computer, controls: Boolean, settings: Settings, hands: Hands, back: () -> Unit) {
    /** Strg and its friends wait for the next key. */
    val held = remember { mutableStateSetOf<Int>() }
    Column(Modifier.fillMaxSize().background(colors.background).safeDrawingPadding()) {
        val name = computer.name
        Bar(name, { SideButton(stringResource(R.string.back), onClick = back) }) {
            TypingField { deletes, text ->
                repeat(deletes) { hands.press(Keys.BACKSPACE, emptyList()) }
                if (text.isNotEmpty()) {
                    hands.type(text, held.sorted())
                    held.clear()
                }
            }
        }
        KeyRow(held) { key ->
            hands.press(key, held.sorted())
            held.clear()
        }
        Box(
            Modifier.weight(1f).fillMaxWidth().padding(horizontal = 12.dp)
                .border(1.dp, if (controls) colors.signal else colors.border, RoundedCornerShape(14.dp))
                .background(colors.card, RoundedCornerShape(14.dp))
                .testTag("pad")
                .touchpad(settings, hands),
            Alignment.Center,
        ) {
            val hint = when {
                !computer.linked -> stringResource(R.string.pad_lost, name)
                !controls -> stringResource(R.string.pad_busy, name)
                else -> stringResource(R.string.pad_hint)
            }
            Hint(hint, Modifier.padding(32.dp))
        }
        Row(
            Modifier.fillMaxWidth().padding(12.dp).height(68.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            val part = Modifier.weight(1f).fillMaxHeight()
            PadButton(stringResource(R.string.left_button), MouseButton.Left, hands, part)
            PadButton(stringResource(R.string.right_button), MouseButton.Right, hands, part)
        }
    }
}

@Composable
private fun Modifier.touchpad(settings: Settings, hands: Hands): Modifier {
    val touch = remember(settings) { Touch(settings::speed, settings::reverse) }
    DisposableEffect(touch) {
        onDispose { touch.cancel().forEach(hands::act) }
    }
    return pointerInput(touch, hands) {
        awaitPointerEventScope {
            try {
                while (true) {
                    val event = awaitPointerEvent()
                    val down = event.changes.filter { it.pressed }.map {
                        Finger(it.id.value, it.position.x.toDp().value, it.position.y.toDp().value)
                    }
                    event.changes.forEach { it.consume() }
                    val now = event.changes.maxOf { it.uptimeMillis }
                    touch.update(down, now).forEach(hands::act)
                }
            } finally {
                touch.cancel().forEach(hands::act)
            }
        }
    }
}

/** Stays down as long as the finger, so the other hand can drag. */
@Composable
private fun PadButton(name: String, button: MouseButton, hands: Hands, modifier: Modifier) {
    var down by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(14.dp)
    fun click() {
        hands.act(Gesture.Press(button, true))
        hands.act(Gesture.Press(button, false))
    }
    Box(
        modifier
            .border(1.dp, if (down) colors.accent else colors.border, shape)
            .background(if (down) colors.accent.copy(alpha = 0.25f) else colors.well, shape)
            .semantics {
                contentDescription = name
                role = Role.Button
                onClick { click(); true }
            }
            .pointerInput(button, hands) {
                awaitEachGesture {
                    awaitFirstDown(pass = PointerEventPass.Main).consume()
                    down = true
                    hands.act(Gesture.Press(button, true))
                    try {
                        waitForUpOrCancellation()
                    } finally {
                        down = false
                        hands.act(Gesture.Press(button, false))
                    }
                }
            },
    )
}

@Composable
private fun KeyRow(held: MutableSet<Int>, press: (Int) -> Unit) {
    Row(
        Modifier.horizontalScroll(rememberScrollState()).padding(12.dp),
        Arrangement.spacedBy(6.dp),
    ) {
        val hold = @Composable { name: Int, key: Int ->
            SideButton(stringResource(name), on = key in held) { if (!held.add(key)) held.remove(key) }
        }
        val key = @Composable { name: Int, key: Int ->
            SideButton(stringResource(name)) { press(key) }
        }
        /** An arrow says nothing to somebody who listens. */
        val arrow = @Composable { sign: String, name: Int, key: Int ->
            val words = stringResource(name)
            SideButton(sign, Modifier.semantics { contentDescription = words }) { press(key) }
        }
        key(R.string.key_escape, Keys.ESCAPE)
        key(R.string.key_tab, Keys.TAB)
        hold(R.string.key_control, Keys.CONTROL)
        hold(R.string.key_alt, Keys.ALT)
        hold(R.string.key_super, Keys.SUPER)
        arrow("←", R.string.key_left, Keys.LEFT)
        arrow("↑", R.string.key_up, Keys.UP)
        arrow("↓", R.string.key_down, Keys.DOWN)
        arrow("→", R.string.key_right, Keys.RIGHT)
        key(R.string.key_delete, Keys.DELETE)
        key(R.string.key_home, Keys.HOME)
        key(R.string.key_end, Keys.END)
    }
}

/** Something to delete, so that the keyboard tells about the key for it. */
private const val FILL = "          "

/** The button that opens the keyboard, and the field that it writes into. */
@Composable
private fun TypingField(change: (deletes: Int, text: String) -> Unit) {
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    var open by remember { mutableStateOf(false) }
    val empty = TextFieldValue(FILL, TextRange(FILL.length))
    var field by remember { mutableStateOf(empty) }
    Box {
        BasicTextField(
            field,
            { new ->
                val edit = edit(field.text, new.text)
                change(edit.deletes, edit.text)
                // Words only change while they are being written.
                val done = new.composition == null || new.text.length < FILL.length
                field = if (done && (edit.deletes > 0 || edit.text.isNotEmpty())) empty else new
            },
            Modifier.size(1.dp).alpha(0f).testTag("typing").focusRequester(focus)
                .onFocusChanged { open = it.isFocused },
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Text),
        )
        SideButton(stringResource(R.string.keyboard), on = open) {
            if (!open) focus.requestFocus()
            keyboard?.show()
        }
    }
}
