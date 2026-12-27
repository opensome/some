package dev.odest.some.ui.tools

import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Movie
import androidx.compose.material.icons.outlined.MusicNote
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import dev.odest.some.R
import dev.odest.some.core.LinkDownload
import dev.odest.some.core.LinkQuality
import dev.odest.some.player.qualityName
import dev.odest.some.settings.AppSettings
import dev.odest.some.ui.components.CoverCorner
import dev.odest.some.ui.components.EdgePadding
import dev.odest.some.ui.components.ItemGap
import dev.odest.some.ui.components.SheetBottomPadding
import dev.odest.some.ui.components.SheetButtonHeight
import dev.odest.some.ui.components.SheetContentHorizontalPadding
import dev.odest.some.ui.components.SheetContentTopPadding
import dev.odest.some.ui.components.SheetFieldToButtonGap
import dev.odest.some.ui.components.SheetTitle
import dev.odest.some.ui.components.rememberPanelSheetState
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** What to download of a video: the places of its quality and of that one's sound, or its sound alone. */
internal class DownloadChoice(val name: String, val quality: Int, val sound: Int, val onlySound: Boolean)

/**
 * Asks what the video that [download] is should be called, and what of it is wanted. The best quality up to the
 * one from Settings is chosen already.
 *
 * @param onDrop Called when it is closed without an answer, which is not wanting the video.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun DownloadChoiceSheet(
    download: LinkDownload,
    onChoose: (DownloadChoice) -> Unit,
    onDrop: () -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val sheetState = rememberPanelSheetState()
    val scope = rememberCoroutineScope()
    val name = rememberTextFieldState(download.name.substringBeforeLast('.'))
    val qualities = download.qualities
    var quality by rememberSaveable(download.id) { mutableIntStateOf(-1) }
    var sound by rememberSaveable(download.id) { mutableIntStateOf(0) }
    var onlySound by rememberSaveable(download.id) { mutableStateOf(false) }
    LaunchedEffect(download.id) {
        if (quality >= 0) return@LaunchedEffect
        val most = AppSettings(context).downloadQuality.first()
        quality = qualities.indexOfFirst { it.lines <= most }.takeIf { it >= 0 } ?: qualities.lastIndex
    }
    ModalBottomSheet(
        onDismissRequest = {
            onDrop()
            onDismiss()
        },
        sheetState = sheetState,
    ) {
        SheetTitle(stringResource(R.string.downloader_choosing))
        Column(
            Modifier
                .weight(1f, fill = false)
                .verticalScroll(rememberScrollState())
                .padding(start = SheetContentHorizontalPadding, end = SheetContentHorizontalPadding, top = SheetContentTopPadding),
        ) {
            OutlinedTextField(
                state = name,
                label = { Text(stringResource(R.string.name)) },
                lineLimits = TextFieldLineLimits.SingleLine,
                shape = RoundedCornerShape(CoverCorner),
                modifier = Modifier.fillMaxWidth(),
            )
            Label(R.string.downloader_format)
            Row(horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
                val formats = listOf(R.string.video to Icons.Outlined.Movie, R.string.downloader_sound to Icons.Outlined.MusicNote)
                formats.forEachIndexed { index, (label, icon) ->
                    val isSound = index == 1
                    ToggleButton(
                        checked = onlySound == isSound,
                        onCheckedChange = { onlySound = isSound },
                        shapes = if (isSound) ButtonGroupDefaults.connectedTrailingButtonShapes() else ButtonGroupDefaults.connectedLeadingButtonShapes(),
                        // The default is hardly told from the sheet.
                        colors = ToggleButtonDefaults.colors(containerColor = MaterialTheme.colorScheme.surfaceContainerHighest),
                        modifier = Modifier.weight(1f).semantics { role = Role.RadioButton },
                    ) {
                        Icon(icon, contentDescription = null, modifier = Modifier.size(ToggleButtonDefaults.IconSize))
                        Spacer(Modifier.size(ToggleButtonDefaults.IconSpacing))
                        Text(stringResource(label), maxLines = 1)
                    }
                }
            }
            // One that nobody knows anything of is nothing to choose.
            if (!onlySound && (qualities.size > 1 || qualities.any { it.lines > 0 })) {
                Label(R.string.downloader_quality)
                Options(
                    options = qualities.map { nameOf(it) to it.size?.let { size -> Formatter.formatShortFileSize(context, size) } },
                    picked = quality,
                    onPick = {
                        // Another quality may have other sounds.
                        if (it != quality) sound = 0
                        quality = it
                    },
                )
            }
            val sounds = qualities.getOrNull(quality)?.sounds.orEmpty()
            if (sounds.isNotEmpty()) {
                Label(R.string.downloader_audio)
                Options(sounds.map { it to null }, picked = sound, onPick = { sound = it })
            }
        }
        Button(
            onClick = {
                val choice = DownloadChoice(name.text.toString().trim(), quality, sound, onlySound)
                scope.launch { sheetState.hide() }.invokeOnCompletion {
                    onChoose(choice)
                    onDismiss()
                }
            },
            enabled = name.text.isNotBlank() && quality >= 0,
            shapes = ButtonDefaults.shapes(),
            modifier = Modifier
                .padding(
                    start = SheetContentHorizontalPadding,
                    end = SheetContentHorizontalPadding,
                    top = SheetFieldToButtonGap,
                    bottom = SheetBottomPadding,
                )
                .fillMaxWidth()
                .height(SheetButtonHeight),
        ) { Text(stringResource(R.string.download)) }
    }
}

/** What stands over the choices of one kind. */
@Composable
private fun Label(text: Int) = Text(
    text = stringResource(text),
    style = MaterialTheme.typography.titleSmall,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.padding(top = EdgePadding, bottom = ItemGap).semantics { heading() },
)

/** The [options] as radio choices, each with what there is to say at its end. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Options(options: List<Pair<String, String?>>, picked: Int, onPick: (Int) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
        options.forEachIndexed { index, (name, end) ->
            SegmentedListItem(
                selected = index == picked,
                onClick = { onPick(index) },
                shapes = ListItemDefaults.segmentedShapes(index, options.size),
                colors = ListItemDefaults.segmentedColors(),
                leadingContent = { RadioButton(selected = index == picked, onClick = null) },
                trailingContent = end?.let { { Text(it, style = MaterialTheme.typography.bodyMedium) } },
            ) { Text(name) }
        }
    }
}

@Composable
private fun nameOf(quality: LinkQuality): String = when (quality.lines) {
    // Nobody says how large it is.
    0 -> stringResource(R.string.video)
    else -> qualityName("${quality.lines}p${quality.rate ?: ""}", quality.lines)
}
