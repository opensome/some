package dev.odest.some.library

import android.content.Context
import android.database.Cursor
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.provider.MediaStore
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private const val TAG = "FileInfo"

/**
 * What there is to know about a song or a video on the device. What isn't known is null.
 *
 * @property width How wide the picture of a video is as it is shown, as [height] is.
 * @property bitrate The bits per second of the whole file.
 * @property folder Where it is, such as "Music/Album".
 * @property dateAdded When it was added to the device, in seconds since the epoch.
 */
data class FileInfo(
    val name: String?,
    val sizeBytes: Long?,
    val durationMs: Long?,
    val width: Int?,
    val height: Int?,
    val bitrate: Long?,
    val folder: String?,
    val dateAdded: Long?,
) {
    /** What kind of file it is, by its ending, such as "MP3". */
    val format: String? get() = name?.substringAfterLast('.', "")?.uppercase()?.ifEmpty { null }

    companion object {
        /** Reads the file at [uri]. A file from another app says less than one in MediaStore. */
        suspend fun read(context: Context, uri: Uri): FileInfo = withContext(Dispatchers.IO) {
            val listed = context.listed(uri)
            val inside = context.inside(uri)
            // Phones film upright by turning a picture that lies on its side.
            val isTurned = inside[MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION] in setOf(90L, 270L)
            val width = inside[MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH]?.toInt()
            val height = inside[MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT]?.toInt()
            FileInfo(
                name = listed.name,
                sizeBytes = listed.sizeBytes,
                durationMs = inside[MediaMetadataRetriever.METADATA_KEY_DURATION],
                width = if (isTurned) height else width,
                height = if (isTurned) width else height,
                bitrate = inside[MediaMetadataRetriever.METADATA_KEY_BITRATE],
                folder = listed.folder,
                dateAdded = listed.dateAdded,
            )
        }
    }
}

/** What the app the file belongs to, or MediaStore, says about it. */
private class Listed(
    val name: String? = null,
    val sizeBytes: Long? = null,
    val folder: String? = null,
    val dateAdded: Long? = null,
)

private fun Context.listed(uri: Uri): Listed = try {
    // Every column, since other apps have only some and refuse to be asked for the rest.
    contentResolver.query(uri, null, null, null, null)?.use { cursor ->
        if (!cursor.moveToFirst()) return@use null
        val path = cursor.text(@Suppress("DEPRECATION") MediaStore.MediaColumns.DATA)
        Listed(
            name = cursor.text(MediaStore.MediaColumns.DISPLAY_NAME),
            sizeBytes = cursor.number(MediaStore.MediaColumns.SIZE),
            // Before Android 10 there is only the whole path.
            folder = (cursor.text(MediaStore.MediaColumns.RELATIVE_PATH) ?: path?.substringBeforeLast('/', ""))
                ?.trimEnd('/')
                ?.ifEmpty { null },
            dateAdded = cursor.number(MediaStore.MediaColumns.DATE_ADDED),
        )
    }
} catch (e: RuntimeException) {
    Log.w(TAG, "Couldn't look up a file", e)
    null
} ?: Listed()

private fun Cursor.text(column: String): String? =
    getColumnIndex(column).takeIf { it >= 0 }?.let(::getString)?.ifBlank { null }

private fun Cursor.number(column: String): Long? =
    getColumnIndex(column).takeIf { it >= 0 }?.let(::getLong)?.takeIf { it > 0 }

private val InsideKeys = listOf(
    MediaMetadataRetriever.METADATA_KEY_DURATION,
    MediaMetadataRetriever.METADATA_KEY_BITRATE,
    MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH,
    MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT,
    MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION,
)

/** The numbers above zero among [InsideKeys] that the file itself has. */
private fun Context.inside(uri: Uri): Map<Int, Long> {
    val retriever = MediaMetadataRetriever()
    return try {
        retriever.setDataSource(this, uri)
        InsideKeys.mapNotNull { key ->
            retriever.extractMetadata(key)?.toLongOrNull()?.takeIf { it > 0 }?.let { key to it }
        }.toMap()
    } catch (e: RuntimeException) {
        // It is damaged, or gone.
        Log.w(TAG, "Couldn't read a file", e)
        emptyMap()
    } finally {
        retriever.release()
    }
}
