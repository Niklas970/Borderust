package io.github.niklas970.borderust

import org.json.JSONObject

/** What the part in Rust is doing. */
sealed interface Stage {
    /** Not paired yet. */
    data object Alone : Stage
    data object Searching : Stage
    data class CompareCode(val peer: String, val code: String) : Stage
    data class AwaitPeer(val peer: String) : Stage
    data object Sharing : Stage
    data class Failed(val reason: String) : Stage
}

data class Transfer(val sending: Boolean, val done: Long, val total: Long)

data class Computer(
    val id: String,
    val name: String,
    val linked: Boolean = false,
    val outdated: Boolean = false,
    val version: String? = null,
    val transfer: Transfer? = null,
)

data class State(
    val stage: Stage = Stage.Sharing,
    val computers: List<Computer> = emptyList(),
    /** The computer that the finger controls right now. */
    val controls: String? = null,
)

sealed interface News {
    data class Changed(val state: State) : News
    /** This was copied on a computer. */
    data class Text(val text: String) : News
    /** The same with files. */
    data class Files(val paths: List<String>) : News
    /** Files that a computer sent are there. */
    data object Saved : News
    /** Nothing is on its way to a computer any more. */
    data class Sent(val error: String?) : News
    data class Notice(val text: String) : News
    data object NothingNew : News
}

private fun JSONObject.text(name: String): String? = if (isNull(name)) null else getString(name)

private fun JSONObject.list(name: String) = getJSONArray(name).let { all ->
    List(all.length()) { all.get(it) }
}

private fun readStage(stage: JSONObject) = when (val name = stage.getString("is")) {
    "alone" -> Stage.Alone
    "searching" -> Stage.Searching
    "compareCode" -> Stage.CompareCode(stage.getString("peer"), stage.getString("code"))
    "awaitPeer" -> Stage.AwaitPeer(stage.getString("peer"))
    "sharing" -> Stage.Sharing
    "failed" -> Stage.Failed(stage.getString("reason"))
    else -> error("unknown stage $name")
}

private fun readComputer(computer: JSONObject) = Computer(
    id = computer.getString("id"),
    name = computer.getString("name"),
    linked = computer.getBoolean("linked"),
    outdated = computer.getBoolean("outdated"),
    version = computer.text("version"),
    transfer = computer.optJSONObject("transfer")?.let {
        Transfer(it.getBoolean("sending"), it.getLong("done"), it.getLong("total"))
    },
)

fun readNews(json: String): News {
    val news = JSONObject(json)
    return when (val name = news.getString("news")) {
        "state" -> News.Changed(
            State(
                stage = readStage(news.getJSONObject("stage")),
                computers = news.list("computers").map { readComputer(it as JSONObject) },
                controls = news.text("controls"),
            ),
        )
        "text" -> News.Text(news.getString("text"))
        "files" -> News.Files(news.list("paths").map { it as String })
        "saved" -> News.Saved
        "sent" -> News.Sent(news.text("error"))
        "notice" -> News.Notice(news.getString("text"))
        "nothingNew" -> News.NothingNew
        else -> error("unknown news $name")
    }
}
