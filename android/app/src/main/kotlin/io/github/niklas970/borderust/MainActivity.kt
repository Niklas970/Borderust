package io.github.niklas970.borderust

import android.Manifest
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat

class MainActivity : ComponentActivity() {
    private val settings get() = (application as App).settings
    private val link get() = (application as App).link

    /** The computer whose touchpad is open. */
    private var pad by mutableStateOf<String?>(null)
    private var inSettings by mutableStateOf(false)
    /** The computer for which a text is being written. */
    private var writing by mutableStateOf<String?>(null)
    /** The computer for which files are being chosen. */
    private var choosing: String? = null

    private val chooser = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        val id = choosing
        if (id != null && uris.isNotEmpty()) link.give(id, Parcel.Files(uris))
        choosing = null
    }

    /** Without it, the connection works, too. Only its note stays hidden. */
    private val asker = registerForActivityResult(ActivityResultContracts.RequestPermission()) {}

    private val fast by lazy {
        val wifi = getSystemService(WifiManager::class.java)
        wifi?.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "borderust:touchpad")
            ?.apply { setReferenceCounted(false) }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        choosing = savedInstanceState?.getString(CHOOSING)
        if (savedInstanceState == null) take(intent)
        setContent {
            BorderustTheme {
                Surface(color = colors.background) { Window() }
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(CHOOSING, choosing)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    override fun onStart() {
        super.onStart()
        link.show(true)
    }

    override fun onResume() {
        super.onResume()
        pad?.let(::control)
    }

    override fun onPause() {
        // Nobody sees any more what the mouse does.
        if (pad != null) control(null)
        super.onPause()
    }

    override fun onStop() {
        link.show(false)
        super.onStop()
    }

    private fun control(id: String?) {
        link.control(id)
        if (id != null) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            fast?.acquire()
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            fast?.release()
        }
    }

    private fun openPad(id: String?) {
        pad = id
        control(id)
    }

    /** Something that was shared with this app. */
    private fun take(intent: Intent) {
        val uris = when (intent.action) {
            Intent.ACTION_SEND ->
                listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
            Intent.ACTION_SEND_MULTIPLE ->
                IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            else -> return
        }
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        link.parcel = when {
            uris.isNotEmpty() -> Parcel.Files(uris)
            !text.isNullOrEmpty() -> Parcel.Text(text)
            else -> null
        }
    }

    private fun copied(): String {
        val clip = getSystemService(ClipboardManager::class.java).primaryClip
        return clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
    }

    @Composable
    private fun Window() {
        val state = link.state
        link.notice?.let { notice ->
            LaunchedEffect(notice) {
                Toast.makeText(this@MainActivity, notice, Toast.LENGTH_LONG).show()
                link.notice = null
            }
        }
        // It may have been removed.
        val computer = state.computers.find { it.id == pad }
        when {
            computer != null -> {
                BackHandler { openPad(null) }
                Pad(computer, state.controls == computer.id, settings, hands) { openPad(null) }
            }
            inSettings -> {
                BackHandler { inSettings = false }
                SettingsPage(settings, ::stayConnected) { inSettings = false }
            }
            else -> Home(state, actions)
        }
        state.computers.find { it.id == writing }?.let { target ->
            TextDialog(target.name, ::copied, { writing = null }) { text ->
                writing = null
                link.give(target.id, Parcel.Text(text))
            }
        }
        link.parcel?.let { parcel ->
            val give = { id: String ->
                link.parcel = null
                link.give(id, parcel)
            }
            val only = state.computers.singleOrNull()
            if (only != null) {
                LaunchedEffect(parcel) { give(only.id) }
            } else if (state.computers.isNotEmpty()) {
                ShareDialog(state.computers, { link.parcel = null }, give)
            }
        }
    }

    private fun stayConnected(on: Boolean) {
        settings.changeBackground(on)
        link.settle()
        if (on && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            asker.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    private val hands = object : Hands {
        override fun act(gesture: Gesture) = link.act(gesture)
        override fun type(text: String, held: Collection<Int>) = link.type(text, settings.layout, held)
        override fun press(key: Int, held: Collection<Int>) = link.press(key, held)
    }

    private val actions = object : Actions {
        override fun pair(address: String?) = link.pair(address)
        override fun answer(same: Boolean) = link.answer(same)
        override fun goBack() = link.goBack()
        override fun openPad(id: String) = this@MainActivity.openPad(id)
        override fun chooseFiles(id: String) {
            choosing = id
            chooser.launch(arrayOf("*/*"))
        }
        override fun writeText(id: String) {
            writing = id
        }
        override fun fetch(id: String) = link.fetch(id)
        override fun remove(id: String) = link.remove(id)
        override fun cancelTransfer(id: String) = link.cancelTransfer(id)
        override fun openSettings() {
            inSettings = true
        }
    }

    private companion object {
        const val CHOOSING = "choosing"
    }
}

@Composable
fun TextDialog(name: String, copied: () -> String, close: () -> Unit, send: (String) -> Unit) {
    var text by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(stringResource(R.string.text_title, name)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Hint(stringResource(R.string.text_hint))
                OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth(), minLines = 3, maxLines = 8)
                TextButton({ text += copied() }) { Text(stringResource(R.string.text_paste)) }
            }
        },
        confirmButton = {
            TextButton({ send(text) }, enabled = text.isNotEmpty()) { Text(stringResource(R.string.send)) }
        },
        dismissButton = { TextButton(close) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
fun ShareDialog(computers: List<Computer>, close: () -> Unit, give: (String) -> Unit) {
    AlertDialog(
        onDismissRequest = close,
        title = { Text(stringResource(R.string.share_title)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (computer in computers) {
                    SideButton(computer.name, Modifier.fillMaxWidth()) { give(computer.id) }
                }
            }
        },
        confirmButton = {},
        dismissButton = { TextButton(close) { Text(stringResource(R.string.cancel)) } },
    )
}
