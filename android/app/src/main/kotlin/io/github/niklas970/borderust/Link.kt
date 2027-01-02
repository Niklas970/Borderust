package io.github.niklas970.borderust

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings.Global
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors
import kotlin.concurrent.thread

/** Something to send as soon as the computer is there. */
sealed interface Parcel {
    data class Text(val text: String) : Parcel
    data class Files(val uris: List<Uri>) : Parcel
}

/** The part in Rust as the windows see it. Belongs to the main thread. */
class Link(private val context: Context, private val settings: Settings) {
    var state by mutableStateOf(State())
        private set
    /** The last thing worth telling. */
    var notice by mutableStateOf<String?>(null)
    /** Without an id, the user still has to choose the computer. */
    var parcel by mutableStateOf<Parcel?>(null)
    /** Parcels for computers that are not there yet. */
    private val waiting = mutableStateListOf<Pair<String, Parcel>>()
    /** Files are on their way, or about to be. */
    var busy by mutableStateOf(false)
        private set

    private val files = Files(context)
    private val main = Handler(Looper.getMainLooper())
    private val disk = Executors.newSingleThreadExecutor()
    private var reader: Thread? = null
    private val wifi = context.getSystemService(WifiManager::class.java)
    private val multicast = wifi?.createMulticastLock("borderust")?.apply { setReferenceCounted(false) }

    private val stopLater = Runnable { stop() }
    /** The app is on the screen. */
    private var front = false
    private var leaving = false
    private var serving = false

    /** The app came to the screen or left it. */
    fun show(front: Boolean) {
        this.front = front
        if (front) start()
        settle()
    }

    /** Stays connected only as long as there is a reason. */
    fun settle() {
        val needed = settings.background || busy || state.computers.any { it.transfer != null }
        if (needed != serving && (front || !needed)) {
            serving = needed
            LinkService.run(context, needed)
        }
        val leaves = !front && !serving
        if (leaves == leaving) return
        leaving = leaves
        // The user may only choose a file in another app and come back.
        if (leaves) main.postDelayed(stopLater, PATIENCE) else main.removeCallbacks(stopLater)
    }

    /** Does nothing if it is running. */
    private fun start() {
        if (reader != null) return
        files.forgetOutgoing()
        // Without it, the phone ignores what the computers announce.
        multicast?.acquire()
        val setup = JSONObject()
            .put("config", context.filesDir.path)
            .put("received", files.received.path)
            .put("downloads", files.downloads.path)
            .put("name", phoneName())
            .put("german", isGerman())
        Native.start(setup.toString())?.let {
            state = State(Stage.Failed(it))
            return
        }
        reader = thread(name = "news") {
            val own = Thread.currentThread()
            while (!own.isInterrupted) {
                val news = Native.next()?.let(::readNews) ?: continue
                main.post { if (reader === own) heard(news) }
            }
        }
        publish(files.arrived())
    }

    fun stop() {
        serving = false
        reader?.interrupt()
        reader = null
        Native.stop()
        multicast?.release()
        busy = false
        state = state.copy(computers = state.computers.map { it.copy(linked = false, transfer = null) }, controls = null)
    }

    private fun phoneName(): String {
        val name = Global.getString(context.contentResolver, Global.DEVICE_NAME)
        return name?.takeIf(String::isNotBlank) ?: Build.MODEL
    }

    private fun tell(text: Int, vararg parts: Any) {
        notice = context.getString(text, *parts)
    }

    internal fun heard(news: News) {
        when (news) {
            is News.Changed -> {
                state = news.state
                deliver()
            }
            is News.Text -> {
                copy(news.text)
                tell(R.string.text_received)
            }
            is News.Files -> publish(news.paths.map(::File))
            News.Saved -> publish(files.arrived())
            is News.Sent -> {
                if (busy) {
                    busy = false
                    disk.execute(files::forgetOutgoing)
                }
                if (news.error == null) tell(R.string.files_sent) else notice = news.error
            }
            is News.Notice -> notice = news.text
            News.NothingNew -> tell(R.string.nothing_new)
        }
        settle()
    }

    private fun copy(text: String) {
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        clipboard.setPrimaryClip(ClipData.newPlainText("Borderust", text))
    }

    private fun publish(arrived: List<File>) {
        if (arrived.isEmpty()) return
        disk.execute {
            // Another call may have been faster.
            val present = arrived.filter(File::exists)
            val failed = present.firstNotNullOfOrNull { file ->
                runCatching { files.publish(file) }.exceptionOrNull()
            }
            val names = present.joinToString { it.name }
            main.post {
                when {
                    failed != null -> tell(R.string.files_failed, failed.message.orEmpty())
                    present.isNotEmpty() -> tell(R.string.files_saved, names)
                }
            }
        }
    }

    private fun name(id: String) = state.computers.find { it.id == id }?.name.orEmpty()

    /** Sends it now, or as soon as the computer is there. */
    fun give(id: String, parcel: Parcel) {
        waiting += id to parcel
        deliver()
        if (waiting.isNotEmpty()) tell(R.string.share_waiting, name(id))
    }

    private fun deliver() {
        val ready = waiting.filter { (id, _) -> state.computers.any { it.id == id && it.linked } }
        waiting -= ready
        for ((id, parcel) in ready) {
            when (parcel) {
                is Parcel.Text -> {
                    command("sendText") { put("id", id).put("text", parcel.text) }
                    tell(R.string.text_sent, name(id))
                }
                is Parcel.Files -> sendFiles(id, parcel.uris)
            }
        }
    }

    private fun sendFiles(id: String, uris: List<Uri>) {
        busy = true
        settle()
        disk.execute {
            val paths = runCatching { files.collect(uris) }
            main.post {
                paths.onSuccess { all ->
                    command("sendFiles") { put("id", id).put("paths", JSONArray(all)) }
                }.onFailure {
                    busy = false
                    tell(R.string.files_unreadable)
                }
            }
        }
    }

    /** After a pairing that went wrong or was not wanted any more. */
    fun goBack() = command("start")

    fun pair(address: String? = null) = command("pair") { put("address", address ?: JSONObject.NULL) }

    fun answer(same: Boolean) = command("sameCode") { put("same", same) }

    fun remove(id: String) = command("remove") { put("id", id) }

    fun cancelTransfer(id: String) {
        busy = false
        command("cancelTransfer") { put("id", id) }
    }

    fun fetch(id: String) = command("fetch") { put("id", id) }

    fun control(id: String?) = command("control") { put("id", id ?: JSONObject.NULL) }

    fun act(gesture: Gesture) = when (gesture) {
        is Gesture.Move -> command("move") { put("x", gesture.x.toDouble()).put("y", gesture.y.toDouble()) }
        is Gesture.Press -> command("press") {
            put("button", gesture.button.name.lowercase()).put("down", gesture.down)
        }
        is Gesture.Scroll -> command("scroll") { put("x", gesture.x).put("y", gesture.y) }
    }

    fun type(text: String, layout: Layout, held: Collection<Int>) = command("type") {
        put("text", text).put("layout", layout.key).put("held", JSONArray(held))
    }

    fun press(key: Int, held: Collection<Int>) = command("key") {
        put("key", key).put("held", JSONArray(held))
    }

    private fun command(name: String, fill: JSONObject.() -> JSONObject = { this }) {
        Native.send(JSONObject().put("do", name).fill().toString())
    }

    private companion object {
        const val PATIENCE = 60_000L
    }
}
