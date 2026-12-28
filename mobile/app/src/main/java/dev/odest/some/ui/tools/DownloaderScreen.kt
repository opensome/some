package dev.odest.some.ui.tools

import android.content.ClipData
import android.content.Context
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.odest.some.R
import dev.odest.some.core.LinkDownload
import dev.odest.some.core.LinkStage
import dev.odest.some.core.linksIn
import dev.odest.some.download.Downloads
import dev.odest.some.download.LinkDownloads
import dev.odest.some.download.VideoToDownload
import dev.odest.some.download.canPass
import dev.odest.some.download.statusText
import dev.odest.some.share.YouTubeLink
import dev.odest.some.share.parseTypedYouTubeLink
import dev.odest.some.transfer.SavedFile
import dev.odest.some.transfer.mimeType
import dev.odest.some.transfer.sharedFolder
import dev.odest.some.ui.components.ContainerCorner
import dev.odest.some.ui.components.CoverCorner
import dev.odest.some.ui.components.EdgePadding
import dev.odest.some.ui.components.GroupGap
import dev.odest.some.ui.components.ListMaxWidth
import dev.odest.some.ui.components.LocalVideoDownloader
import dev.odest.some.ui.components.SegmentGap
import dev.odest.some.ui.components.SheetButtonHeight
import dev.odest.some.ui.components.SheetFieldToButtonGap
import dev.odest.some.ui.components.SupportingGap
import dev.odest.some.ui.components.rememberDownloadRequest
import dev.odest.some.ui.components.segmentedShape
import kotlinx.coroutines.launch

private val RowWidth = Modifier.widthIn(max = ListMaxWidth)

/** What stands for a video that hasn't its own ending yet, for its picture. */
private const val SOME_VIDEO = "video.mp4"

/**
 * Downloads what links lead to: a field for them over what is on its way and what is there. If Settings
 * says to ask, a video is asked about once it is known in which qualities there is one. It opens over the Tools tab.
 *
 * @param onPlayFile Called to play a song or a video that was downloaded.
 */
@Composable
internal fun DownloaderScreen(
    bottomPadding: Dp,
    onBack: () -> Unit,
    onPlayFile: (uri: Uri, isAudio: Boolean) -> Unit,
) {
    val context = LocalContext.current
    LifecycleStartEffect(Unit) {
        LinkDownloads.isShown = true
        LinkDownloads.appShown(context)
        onStopOrDispose { LinkDownloads.isShown = false }
    }
    val state by LinkDownloads.state.collectAsStateWithLifecycle()
    val wanted by LinkDownloads.wanted.collectAsStateWithLifecycle()
    val (done, going) = state.downloads.partition { it.stage is LinkStage.Done }
    // The id of the video that is asked about, and of the download that is asked whether to drop it.
    var chosen by rememberSaveable { mutableStateOf<String?>(null) }
    var leaving by rememberSaveable { mutableStateOf<String?>(null) }
    val asked = state.downloads.firstOrNull { it.id == chosen && it.stage is LinkStage.Choosing }
    LaunchedEffect(state, wanted, chosen) {
        if (asked != null) return@LaunchedEffect
        chosen = state.downloads.lastOrNull { it.id in wanted && it.stage is LinkStage.Choosing }?.id
    }
    BackHandler(onBack = onBack)

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
        ToolHeader(stringResource(R.string.downloader_title), onBack)
        LazyColumn(
            contentPadding = PaddingValues(start = EdgePadding, top = EdgePadding, end = EdgePadding, bottom = EdgePadding + bottomPadding),
            verticalArrangement = Arrangement.spacedBy(SegmentGap),
            horizontalAlignment = Alignment.CenterHorizontally,
            modifier = Modifier.fillMaxSize(),
        ) {
            item(key = "link") { LinkCard(RowWidth) }
            if (state.downloads.isEmpty()) {
                item(key = "empty") { Empty(RowWidth.padding(top = GroupGap - SegmentGap)) }
            }
            if (going.isNotEmpty()) {
                item(key = "going") { Group(R.string.downloader_going) }
                itemsIndexed(going, key = { _, it -> it.id }) { index, download ->
                    GoingRow(
                        download = download,
                        shape = segmentedShape(index, going.size),
                        onChoose = { chosen = download.id },
                        // Without anything there, there is nothing to lose.
                        onDrop = { if (download.got > 0) leaving = download.id else LinkDownloads.remove(context, listOf(download.id)) },
                        modifier = RowWidth.animateItem(),
                    )
                }
            }
            if (done.isNotEmpty()) {
                item(key = "done") {
                    Group(R.string.downloader_finished) { ClearButton { LinkDownloads.remove(context, done.map { it.id }) } }
                }
                itemsIndexed(done, key = { _, it -> it.id }) { index, download ->
                    DoneRow(download, segmentedShape(index, done.size), onPlayFile, RowWidth.animateItem())
                }
            }
        }
    }

    if (asked != null) {
        DownloadChoiceSheet(
            download = asked,
            onChoose = { choice ->
                LinkDownloads.asked(asked.id)
                LinkDownloads.choose(context, asked.id, choice.name, choice.quality, choice.sound, choice.onlySound)
            },
            onDrop = { LinkDownloads.remove(context, listOf(asked.id)) },
            onDismiss = { chosen = null },
        )
    }
    val left = going.firstOrNull { it.id == leaving }
    // It can end while the user is asked.
    LaunchedEffect(left == null) { if (left == null) leaving = null }
    if (left != null) {
        DropDialog(left.name, onDrop = { LinkDownloads.remove(context, listOf(left.id)) }, onDismiss = { leaving = null })
    }
}

/** A group's title, as far from what is over it as groups are. */
@Composable
private fun Group(title: Int, button: (@Composable () -> Unit)? = null) = Column(RowWidth) {
    Spacer(Modifier.height(GroupGap - SegmentGap * 2))
    GroupHeader(stringResource(title), buttons = button)
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ClearButton(onClick: () -> Unit) =
    TextButton(onClick = onClick, shapes = ButtonDefaults.shapes()) { Text(stringResource(R.string.clear)) }

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Empty(modifier: Modifier) = TransferPanel(
    title = stringResource(R.string.downloader_empty),
    message = stringResource(R.string.downloader_empty_message),
    modifier = modifier,
) { PanelSign(Icons.Outlined.Download, MaterialShapes.Cookie6Sided) }

/** The field for a link, or for several with spaces between, and the button that downloads what they lead to. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun LinkCard(modifier: Modifier) {
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val focus = LocalFocusManager.current
    val scope = rememberCoroutineScope()
    val videos = LocalVideoDownloader.current
    val link = rememberTextFieldState()
    val isEmpty = link.text.isBlank()
    val request = rememberDownloadRequest(onFinished = {})
    val download = {
        val links = linksIn(link.text.toString())
        if (links.isEmpty()) {
            if (!isEmpty) Toast.makeText(context, R.string.downloader_no_link, Toast.LENGTH_SHORT).show()
        } else {
            focus.clearFocus()
            request {
                links.forEach { url ->
                    when (val known = parseTypedYouTubeLink(url)) {
                        is YouTubeLink.Song -> Downloads.downloadSong(context, known.videoId)
                        is YouTubeLink.Video -> videos.download(VideoToDownload(known.videoId, title = null))
                        null -> LinkDownloads.add(context, url)
                    }
                }
                // Those of YouTube show in a notification, as from anywhere else.
                if (links.any { parseTypedYouTubeLink(it) != null } && !videos.asks) {
                    Toast.makeText(context, R.string.download_notification_progress, Toast.LENGTH_SHORT).show()
                }
                link.clearText()
            }
        }
    }
    Surface(
        shape = RoundedCornerShape(ContainerCorner),
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(EdgePadding)) {
            OutlinedTextField(
                state = link,
                label = { Text(stringResource(R.string.downloader_link)) },
                lineLimits = TextFieldLineLimits.SingleLine,
                shape = RoundedCornerShape(CoverCorner),
                // A keyboard would make words of what is in a link.
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                onKeyboardAction = { download() },
                trailingIcon = {
                    if (isEmpty) {
                        FieldButton(Icons.Outlined.ContentPaste, R.string.transfer_paste) {
                            scope.launch {
                                val copied = clipboard.getClipEntry()?.clipData?.text(context)
                                if (copied.isNullOrBlank()) {
                                    Toast.makeText(context, R.string.transfer_nothing_copied, Toast.LENGTH_SHORT).show()
                                } else {
                                    link.setTextAndPlaceCursorAtEnd(copied.trim())
                                }
                            }
                        }
                    } else {
                        FieldButton(Icons.Filled.Close, R.string.clear) { link.clearText() }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            )
            Button(
                onClick = download,
                enabled = !isEmpty,
                shapes = ButtonDefaults.shapes(),
                modifier = Modifier.padding(top = SheetFieldToButtonGap).fillMaxWidth().height(SheetButtonHeight),
            ) { Text(stringResource(R.string.download)) }
        }
    }
}

private fun ClipData.text(context: Context): String? = if (itemCount == 0) null else getItemAt(0).coerceToText(context)?.toString()

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun FieldButton(icon: ImageVector, label: Int, onClick: () -> Unit) =
    IconButton(onClick = onClick, shapes = IconButtonDefaults.shapes()) { Icon(icon, contentDescription = stringResource(label)) }

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun RowButton(icon: ImageVector, label: Int, onClick: () -> Unit) =
    FilledTonalIconButton(onClick = onClick, shapes = IconButtonDefaults.shapes()) { Icon(icon, contentDescription = stringResource(label)) }

/** A [download] that isn't there yet, or never will be. */
@Composable
private fun GoingRow(download: LinkDownload, shape: Shape, onChoose: () -> Unit, onDrop: () -> Unit, modifier: Modifier) {
    val context = LocalContext.current
    val stage = download.stage
    val failure = (stage as? LinkStage.Failed)?.failure
    PictureRow(
        title = download.name,
        details = statusText(context, download),
        detailsColor = if (failure != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
        shape = shape,
        // The list that a video comes from counts as a song by its name.
        picture = { FilePicture(if (download.name.endsWith(".m3u8")) SOME_VIDEO else download.name, uri = null) },
        onClick = if (stage is LinkStage.Choosing) onChoose else null,
        below = {
            val bar = Modifier.padding(top = SupportingGap * 2).fillMaxWidth()
            when (stage) {
                LinkStage.Looking, LinkStage.Joining -> Progress(null, still = false, bar)
                LinkStage.Running -> Progress(download.progress, still = false, bar)
                // Without its size there is nothing to say.
                LinkStage.Reconnecting, LinkStage.Paused, LinkStage.Waiting ->
                    if (download.got > 0) download.progress?.let { Progress(it, still = true, bar) }
                else -> {}
            }
        },
        modifier = modifier,
    ) {
        when {
            stage is LinkStage.Paused -> RowButton(Icons.Filled.PlayArrow, R.string.downloader_resume) { LinkDownloads.resume(context, download.id) }
            failure != null -> if (failure.canPass) {
                RowButton(Icons.Outlined.Refresh, R.string.retry) { LinkDownloads.resume(context, download.id) }
            }
            stage is LinkStage.Waiting || (stage is LinkStage.Running || stage is LinkStage.Reconnecting) && download.resumes ->
                RowButton(Icons.Filled.Pause, R.string.player_pause) { LinkDownloads.pause(context, download.id) }
        }
        RowButton(Icons.Filled.Close, if (failure != null) R.string.downloader_remove else R.string.download_cancel, onDrop)
    }
}

/** A [download] that is there, which a tap opens. */
@Composable
private fun DoneRow(download: LinkDownload, shape: Shape, onPlayFile: (uri: Uri, isAudio: Boolean) -> Unit, modifier: Modifier) {
    val context = LocalContext.current
    val place = (download.stage as LinkStage.Done).place
    val file = remember(place, download.name) {
        SavedFile(place.toUri(), download.name, sharedFolder(mimeType(download.name)).path)
    }
    PictureRow(
        title = download.name,
        details = null,
        shape = shape,
        picture = { FilePicture(download.name, file.uri) },
        onClick = {
            if (context.has(file.uri)) {
                open(context, file, onPlayFile)
            } else {
                Toast.makeText(context, R.string.downloader_gone, Toast.LENGTH_SHORT).show()
            }
        },
        modifier = modifier,
    ) {
        RowButton(Icons.Outlined.FolderOpen, R.string.media_show_in_folder) { showInFolder(context, file) }
        RowButton(Icons.Filled.Close, R.string.downloader_remove) { LinkDownloads.remove(context, listOf(download.id)) }
    }
}

/** Whether there is still a file at [uri]. */
private fun Context.has(uri: Uri): Boolean = try {
    contentResolver.openFileDescriptor(uri, "r")?.close() != null
} catch (_: Exception) {
    // Whatever MediaStore threw, it can't be opened.
    false
}

/** Asks before what has come of the file [name] is deleted. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun DropDialog(name: String, onDrop: () -> Unit, onDismiss: () -> Unit) = AlertDialog(
    onDismissRequest = onDismiss,
    icon = { Icon(Icons.Outlined.DeleteOutline, contentDescription = null) },
    title = { Text(stringResource(R.string.downloader_stop_title)) },
    text = { Text(stringResource(R.string.downloader_stop_message, name)) },
    confirmButton = {
        TextButton(
            onClick = {
                onDismiss()
                onDrop()
            },
            shapes = ButtonDefaults.shapes(),
        ) { Text(stringResource(R.string.download_cancel)) }
    },
    dismissButton = {
        TextButton(onClick = onDismiss, shapes = ButtonDefaults.shapes()) { Text(stringResource(R.string.downloader_stop_continue)) }
    },
)
