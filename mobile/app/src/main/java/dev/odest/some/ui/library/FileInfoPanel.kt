package dev.odest.some.ui.library

import android.content.Context
import android.net.Uri
import android.text.format.DateFormat
import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import dev.odest.some.R
import dev.odest.some.library.FileInfo
import dev.odest.some.player.formatTime
import dev.odest.some.ui.components.MenuHeader
import dev.odest.some.ui.components.rememberPanelSheetState
import dev.odest.some.ui.components.sheetChoices
import java.util.Date
import kotlin.math.roundToInt

/** What the file at [uri] says about itself, or null until it has been read. */
@Composable
internal fun rememberFileInfo(uri: Uri): FileInfo? {
    val context = LocalContext.current
    val info by produceState<FileInfo?>(initialValue = null, uri) { value = FileInfo.read(context, uri) }
    return info
}

/**
 * What there is to know about a song or a video on the device, in a bottom sheet that opens in its
 * menu's place, with the same [title], [subtitle], and [art] on top.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun FileInfoSheet(uri: Uri, title: String, subtitle: String?, onDismiss: () -> Unit, art: @Composable () -> Unit) {
    // It opens once it is known how high it is.
    val info = rememberFileInfo(uri) ?: return
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberPanelSheetState()) {
        MenuHeader(title, subtitle, art)
        FileInfoList(info)
    }
}

/** What is known of a file, each on a row under what it is, as one segmented group. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun FileInfoList(info: FileInfo) {
    val facts = info.facts(LocalContext.current)
    Column(
        verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap),
        modifier = Modifier.sheetChoices(),
    ) {
        facts.forEachIndexed { index, (label, fact) ->
            ListItem(
                overlineContent = { Text(stringResource(label)) },
                headlineContent = { Text(fact) },
                colors = ListItemDefaults.segmentedColors(),
                modifier = Modifier.clip(ListItemDefaults.segmentedShapes(index, facts.size).shape),
            )
        }
    }
}

/** What is known of the file, after the name of each. */
private fun FileInfo.facts(context: Context): List<Pair<Int, String>> = listOfNotNull(
    name?.let { R.string.file_info_name to it },
    sizeBytes?.let { R.string.list_sort_size to Formatter.formatShortFileSize(context, it) },
    durationMs?.let { R.string.list_sort_length to formatTime(it) },
    if (width != null && height != null) {
        R.string.file_info_resolution to context.getString(R.string.file_info_pixels, width, height)
    } else {
        format?.let { format ->
            val sound = bitrate?.let { context.getString(R.string.file_info_sound, format, (it / 1_000f).roundToInt()) }
            R.string.file_info_format to (sound ?: format)
        }
    },
    folder?.let { R.string.file_info_folder to it },
    dateAdded?.let { R.string.list_sort_recent to DateFormat.getLongDateFormat(context).format(Date(it * 1_000)) },
)
