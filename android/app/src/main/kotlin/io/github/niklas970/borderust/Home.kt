package io.github.niklas970.borderust

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Locale
import kotlin.math.roundToInt

/** What the user can do on the first page. */
interface Actions {
    fun pair(address: String? = null)
    fun answer(same: Boolean)
    fun goBack()
    fun openPad(id: String)
    fun chooseFiles(id: String)
    fun writeText(id: String)
    fun fetch(id: String)
    fun remove(id: String)
    fun cancelTransfer(id: String)
    fun openSettings()
}

/** Everything below the bar at the top, as wide as it reads well. */
@Composable
fun Page(bar: @Composable () -> Unit, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxSize().background(colors.background).safeDrawingPadding()) {
        bar()
        Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), Alignment.TopCenter) {
            Column(
                Modifier.widthIn(max = 560.dp).fillMaxWidth().padding(20.dp),
                Arrangement.spacedBy(20.dp),
            ) { content() }
        }
    }
}

@Composable
fun Bar(title: String, left: @Composable () -> Unit = {}, right: @Composable () -> Unit = {}) {
    Row(
        Modifier.fillMaxWidth().background(colors.card).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        left()
        Text(
            title,
            Modifier.weight(1f).semantics { heading() },
            fontSize = 17.sp,
            fontWeight = FontWeight.Bold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        right()
    }
}

@Composable
private fun Logo() {
    val shade = Brush.verticalGradient(listOf(Color(0xFF2B323A), Color.Black))
    Box(Modifier.size(34.dp).clip(RoundedCornerShape(8.dp)).background(shade), Alignment.Center) {
        // Launchers cut off the outer third.
        Image(painterResource(R.drawable.icon_foreground), null, Modifier.requiredSize(54.dp))
    }
}

@Composable
fun Home(state: State, actions: Actions) {
    val bar = @Composable {
        Bar("BORDERUST", { Logo() }) {
            SideButton(stringResource(R.string.settings), onClick = actions::openSettings)
        }
    }
    Page(bar) {
        when (val stage = state.stage) {
            Stage.Alone -> {
                Title(stringResource(R.string.alone_title), stringResource(R.string.alone_hint))
                MainButton(stringResource(R.string.pair)) { actions.pair() }
            }
            Stage.Searching -> Searching(actions)
            is Stage.CompareCode -> CompareCode(stage, actions)
            is Stage.AwaitPeer -> {
                Title(stringResource(R.string.await_title), stringResource(R.string.await_hint, stage.peer))
                SideButton(stringResource(R.string.cancel), Modifier.fillMaxWidth(), onClick = actions::goBack)
            }
            is Stage.Failed -> {
                Title(stringResource(R.string.failed_title), stage.reason)
                MainButton(stringResource(R.string.try_again)) { actions.pair() }
                SideButton(stringResource(R.string.back), Modifier.fillMaxWidth(), onClick = actions::goBack)
            }
            Stage.Sharing -> Sharing(state.computers, actions)
        }
    }
}

@Composable
private fun Searching(actions: Actions) {
    var address by rememberSaveable { mutableStateOf("") }
    Title(stringResource(R.string.searching_title), stringResource(R.string.searching_hint))
    LinearProgressIndicator(Modifier.fillMaxWidth(), color = colors.accent, trackColor = colors.well)
    Card {
        Hint(stringResource(R.string.address_label))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            val go = { if (address.isNotBlank()) actions.pair(address) }
            OutlinedTextField(
                address,
                { address = it },
                Modifier.weight(1f),
                placeholder = { Text(stringResource(R.string.address_example), color = colors.muted) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions { go() },
            )
            SideButton(stringResource(R.string.connect), onClick = go)
        }
    }
    SideButton(stringResource(R.string.cancel), Modifier.fillMaxWidth(), onClick = actions::goBack)
}

@Composable
private fun CompareCode(stage: Stage.CompareCode, actions: Actions) {
    Title(stringResource(R.string.code_title), stringResource(R.string.code_hint, stage.peer))
    Card {
        Text(
            stage.code,
            Modifier.align(Alignment.CenterHorizontally).padding(vertical = 12.dp),
            color = colors.accent,
            fontSize = 48.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            maxLines = 1,
        )
    }
    MainButton(stringResource(R.string.code_same)) { actions.answer(true) }
    SideButton(stringResource(R.string.code_other), Modifier.fillMaxWidth()) { actions.answer(false) }
}

@Composable
private fun Sharing(computers: List<Computer>, actions: Actions) {
    val linked = computers.filter(Computer::linked)
    val only = linked.singleOrNull()
    when {
        only != null -> Title(stringResource(R.string.linked_title, only.name), stringResource(R.string.linked_hint))
        linked.isNotEmpty() -> Title(
            pluralStringResource(R.plurals.linked_many, linked.size, linked.size),
            stringResource(R.string.linked_hint),
        )
        computers.size == 1 -> Title(
            stringResource(R.string.waiting_title, computers[0].name),
            stringResource(R.string.waiting_hint),
        )
        else -> Title(stringResource(R.string.waiting_many), stringResource(R.string.waiting_hint))
    }
    for (computer in computers) ComputerCard(computer, actions)
    SideButton(stringResource(R.string.pair_more), Modifier.fillMaxWidth()) { actions.pair() }
}

@Composable
private fun ComputerCard(computer: Computer, actions: Actions) {
    var removing by rememberSaveable(computer.id) { mutableStateOf(false) }
    val (color, words) = when {
        computer.linked -> colors.signal to stringResource(R.string.state_linked)
        computer.outdated && computer.version != null -> colors.danger to
            stringResource(R.string.state_outdated_known, computer.version, BuildConfig.VERSION_NAME)
        computer.outdated -> colors.danger to stringResource(R.string.state_outdated, BuildConfig.VERSION_NAME)
        else -> colors.muted to stringResource(R.string.state_waiting)
    }
    Card {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Spacer(Modifier.size(10.dp).clip(CircleShape).background(color))
            Column(Modifier.weight(1f)) {
                Text(computer.name, fontSize = 18.sp, fontWeight = FontWeight.Bold)
                Hint(words)
            }
            TextButton({ removing = true }) { Text(stringResource(R.string.remove), color = colors.muted) }
        }
        computer.transfer?.let { Progress(it) { actions.cancelTransfer(computer.id) } }
        if (computer.linked) {
            MainButton(stringResource(R.string.touchpad)) { actions.openPad(computer.id) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SideButton(stringResource(R.string.send_files), Modifier.weight(1f)) {
                    actions.chooseFiles(computer.id)
                }
                SideButton(stringResource(R.string.send_text), Modifier.weight(1f)) {
                    actions.writeText(computer.id)
                }
            }
            SideButton(stringResource(R.string.fetch), Modifier.fillMaxWidth()) { actions.fetch(computer.id) }
        }
    }
    if (removing) {
        AlertDialog(
            onDismissRequest = { removing = false },
            title = { Text(stringResource(R.string.really_remove, computer.name)) },
            confirmButton = {
                TextButton({ removing = false; actions.remove(computer.id) }) {
                    Text(stringResource(R.string.remove), color = colors.danger)
                }
            },
            dismissButton = {
                TextButton({ removing = false }) { Text(stringResource(R.string.keep)) }
            },
        )
    }
}

@Composable
private fun Progress(transfer: Transfer, cancel: () -> Unit) {
    val text = if (transfer.sending) R.string.sending else R.string.receiving
    Row(verticalAlignment = Alignment.CenterVertically) {
        Hint(stringResource(text, size(transfer.done), size(transfer.total)), Modifier.weight(1f))
        TextButton(cancel) { Text(stringResource(R.string.cancel)) }
    }
    val part = { transfer.done.toFloat() / transfer.total.coerceAtLeast(1) }
    LinearProgressIndicator(part, Modifier.fillMaxWidth(), color = colors.accent, trackColor = colors.well)
}

internal fun size(bytes: Long): String {
    val megabytes = bytes / 1_048_576.0
    return if (megabytes < 1000) {
        String.format(Locale.getDefault(), "%.0f MB", megabytes)
    } else {
        String.format(Locale.getDefault(), "%.1f GB", megabytes / 1024)
    }
}

/** What the page with the settings needs to know and to change. */
@Composable
fun SettingsPage(settings: Settings, background: (Boolean) -> Unit, back: () -> Unit) {
    val bar = @Composable {
        Bar(stringResource(R.string.settings), { SideButton(stringResource(R.string.back), onClick = back) })
    }
    Page(bar) {
        Card {
            val percent = (settings.speed * 100).roundToInt()
            Row {
                Text(stringResource(R.string.speed), Modifier.weight(1f))
                Text("$percent %", color = colors.muted)
            }
            Slider(settings.speed, { settings.changeSpeed((it * 10).roundToInt() / 10f) }, valueRange = 0.3f..3f)
            Choice(stringResource(R.string.reverse), null, settings.reverse, settings::changeReverse)
        }
        Card {
            Text(stringResource(R.string.layout))
            Hint(stringResource(R.string.layout_hint))
            for (layout in Layout.entries) {
                val name = when (layout) {
                    Layout.German -> R.string.layout_german
                    Layout.English -> R.string.layout_english
                }
                val chosen = settings.layout == layout
                Row(
                    Modifier.fillMaxWidth()
                        .selectable(chosen, role = Role.RadioButton) { settings.changeLayout(layout) },
                    Arrangement.spacedBy(12.dp),
                    Alignment.CenterVertically,
                ) {
                    RadioButton(chosen, null, Modifier.padding(vertical = 12.dp))
                    Text(stringResource(name))
                }
            }
        }
        Card {
            Choice(
                stringResource(R.string.background),
                stringResource(R.string.background_hint),
                settings.background,
                background,
            )
        }
        Hint(stringResource(R.string.version, BuildConfig.VERSION_NAME))
    }
}

@Composable
private fun Choice(name: String, hint: String?, on: Boolean, change: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = change),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
            Text(name)
            if (hint != null) Hint(hint)
        }
        Switch(on, null)
    }
}
