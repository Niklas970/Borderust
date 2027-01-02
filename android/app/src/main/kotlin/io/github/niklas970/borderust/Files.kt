package io.github.niklas970.borderust

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.File
import java.io.IOException

/** Comes before the names of folders whose files are still arriving. */
private const val UNFINISHED = ".borderust-"

/** Files on their way between the computers and the other apps. */
class Files(private val context: Context) {
    val received = File(context.cacheDir, "received")
    val downloads = File(context.filesDir, "downloads")
    private val outgoing = File(context.cacheDir, "outgoing")

    /** Nothing is on its way any more. */
    fun forgetOutgoing() {
        outgoing.deleteRecursively()
    }

    /** Only this app may read what others share, so the files are copied. */
    fun collect(all: List<Uri>): List<String> {
        val folder = File(outgoing, System.nanoTime().toString())
        if (!folder.mkdirs()) throw IOException("no space")
        return all.map { uri ->
            val target = free(folder, safe(nameOf(uri)))
            val source = context.contentResolver.openInputStream(uri) ?: throw IOException("$uri is gone")
            source.use { from -> target.outputStream().use(from::copyTo) }
            target.path
        }
    }

    private fun nameOf(uri: Uri): String {
        val columns = arrayOf(OpenableColumns.DISPLAY_NAME)
        val name = if (uri.scheme == ContentResolver.SCHEME_CONTENT) {
            context.contentResolver.query(uri, columns, null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            }
        } else {
            null
        }
        return name ?: uri.lastPathSegment ?: "Borderust"
    }

    /** Everything that computers have sent. */
    fun arrived(): List<File> =
        downloads.listFiles().orEmpty().filter { !it.name.startsWith(UNFINISHED) }.sorted()

    /** Moves a file or a folder to where the other apps find it. */
    fun publish(file: File) {
        publish(file, "${Environment.DIRECTORY_DOWNLOADS}/Borderust")
        file.deleteRecursively()
    }

    private fun publish(file: File, folder: String) {
        if (file.isDirectory) {
            file.listFiles().orEmpty().forEach { publish(it, "$folder/${file.name}") }
            return
        }
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, file.name)
            put(MediaStore.Downloads.MIME_TYPE, type ?: "application/octet-stream")
            put(MediaStore.Downloads.RELATIVE_PATH, folder)
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val resolver = context.contentResolver
        val place = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            ?: throw IOException(file.name)
        try {
            val target = resolver.openOutputStream(place) ?: throw IOException(file.name)
            target.use { to -> file.inputStream().use { it.copyTo(to) } }
            values.clear()
            values.put(MediaStore.Downloads.IS_PENDING, 0)
            resolver.update(place, values, null, null)
        } catch (error: IOException) {
            resolver.delete(place, null, null)
            throw error
        }
    }
}

/** Another app chose the name, so it must not lead anywhere else. */
internal fun safe(name: String): String {
    val plain = name.map { if (it in "/\\:*?\"<>|" || it.isISOControl()) '_' else it }
    val short = plain.joinToString("").trim().trimStart('.').trimEnd('.', ' ')
    return short.takeLast(120).ifEmpty { "Borderust" }
}

/** Two files with the same name must not meet. */
internal fun free(folder: File, name: String): File {
    val first = File(folder, name)
    val more = generateSequence(2) { it + 1 }.map { number ->
        val ending = first.extension.let { if (it.isEmpty()) "" else ".$it" }
        File(folder, "${first.nameWithoutExtension} ($number)$ending")
    }
    return (sequenceOf(first) + more).first { !it.exists() }
}
