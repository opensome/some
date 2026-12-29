package dev.odest.some.recorder

import android.content.ContentResolver
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import android.util.Log
import androidx.annotation.RequiresApi
import dev.odest.some.download.SharedFolder
import dev.odest.some.library.LocalMedia
import dev.odest.some.library.LocalVideo
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.FileNotFoundException

private const val TAG = "Recorder"

private val Folder = "${SharedFolder.MOVIES.path}/$RECORDINGS/"

/** The recordings on the device, the newest first. */
internal suspend fun recordings(context: Context): List<LocalVideo> {
    val resolver = context.contentResolver
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && Recorder.stage.value == RecorderStage.Idle) {
        withContext(Dispatchers.IO) { finishLeftOnes(resolver) }
    }
    return LocalMedia.videos(resolver, Folder)
}

/**
 * Shows the recordings that the app was ended in the middle of. They can be played as far as they were written, and
 * are only still hidden.
 */
@RequiresApi(Build.VERSION_CODES.R)
private fun finishLeftOnes(resolver: ContentResolver) {
    val hidden = Bundle().apply {
        putString(ContentResolver.QUERY_ARG_SQL_SELECTION, "${MediaStore.MediaColumns.RELATIVE_PATH} = ?")
        putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf(Folder))
        putInt(MediaStore.QUERY_ARG_MATCH_PENDING, MediaStore.MATCH_ONLY)
    }
    val ids = resolver.query(LocalMedia.videoCollection, arrayOf(MediaStore.MediaColumns._ID), hidden, null)?.use { cursor ->
        buildList { while (cursor.moveToNext()) add(cursor.getLong(0)) }
    }.orEmpty()
    for (id in ids) {
        val uri = ContentUris.withAppendedId(MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), id)
        val size = try {
            resolver.openFileDescriptor(uri, "r")?.use { it.statSize } ?: 0
        } catch (e: FileNotFoundException) {
            Log.i(TAG, "A recording is gone", e)
            0
        }
        if (size > 0) {
            resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        } else {
            resolver.delete(uri, null, null)
        }
    }
}
