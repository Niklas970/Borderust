package io.github.niklas970.borderust

import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class FilesTest {
    @get:Rule
    val folder = TemporaryFolder()

    @Test
    fun `names of other apps lead nowhere else`() {
        assertEquals("_.._etc_passwd", safe("/../etc/passwd"))
        assertEquals("Foto 1.jpg", safe(" Foto 1.jpg "))
        assertEquals("a_b_.txt", safe("a:b?.txt"))
        assertEquals("Borderust", safe(".."))
        assertEquals(".jpg", safe("x".repeat(300) + ".jpg").takeLast(4))
    }

    @Test
    fun `two files with the same name both arrive`() {
        val names = List(3) { free(folder.root, "Foto.jpg").also { it.createNewFile() }.name }
        assertEquals(listOf("Foto.jpg", "Foto (2).jpg", "Foto (3).jpg"), names)
        folder.newFile("ohne")
        assertEquals("ohne (2)", free(folder.root, "ohne").name)
    }
}
