package io.github.niklas970.borderust

import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Both languages have to agree on the JSON between them. */
@RunWith(RobolectricTestRunner::class)
class NativeTest {
    @get:Rule
    val folder = TemporaryFolder()

    @After
    fun stop() = Native.stop()

    private fun setup() = JSONObject()
        .put("config", folder.root.path)
        .put("received", folder.root.resolve("received").path)
        .put("downloads", folder.root.resolve("downloads").path)
        .put("name", "Telefon")
        .put("german", true)
        .put("port", 0)

    private fun next(): News {
        repeat(10) { Native.next()?.let { return readNews(it) } }
        error("no news")
    }

    @Test
    fun `it starts, answers and stops`() {
        assertNull(Native.start(setup().toString()))
        assertEquals(News.Changed(State(Stage.Alone)), next())
        Native.send("""{"do": "pair", "address": "zu Hause"}""")
        val failed = (next() as News.Changed).state.stage
        assertEquals(Stage.Failed("Das ist keine gültige Adresse."), failed)
        Native.send("""{"do": "pair", "address": null}""")
        assertEquals(Stage.Searching, (next() as News.Changed).state.stage)
        Native.stop()
        assertNull(Native.next())
    }

    @Test
    fun `a broken setup is explained`() {
        assertTrue(Native.start("{}")!!.isNotEmpty())
    }

    @Test
    fun `all news can be read`() {
        val computer = """{"id": "a", "name": "PC", "linked": true, "outdated": false, "version": "0.3.0",
            "transfer": {"sending": true, "done": 1, "total": 2}}"""
        val state = """{"news": "state", "stage": {"is": "compareCode", "peer": "PC", "code": "1"},
            "computers": [$computer], "controls": "a"}"""
        val pc = Computer("a", "PC", linked = true, version = "0.3.0", transfer = Transfer(true, 1, 2))
        assertEquals(News.Changed(State(Stage.CompareCode("PC", "1"), listOf(pc), "a")), readNews(state))
        assertEquals(News.Files(listOf("/a")), readNews("""{"news": "files", "paths": ["/a"]}"""))
        assertEquals(News.Sent(null), readNews("""{"news": "sent", "error": null}"""))
        assertEquals(News.NothingNew, readNews("""{"news": "nothingNew"}"""))
    }
}
