package dev.odest.some.ui.tools

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.VolumeOff
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.outlined.ContentCut
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.outlined.MicOff
import androidx.compose.material.icons.outlined.RadioButtonChecked
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityCompat
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.odest.some.R
import dev.odest.some.download.Downloads
import dev.odest.some.library.LocalVideo
import dev.odest.some.recorder.Progress
import dev.odest.some.recorder.Recorder
import dev.odest.some.recorder.RecorderPlan
import dev.odest.some.recorder.RecorderService
import dev.odest.some.recorder.RecorderStage
import dev.odest.some.recorder.recordings
import dev.odest.some.settings.AppSettings
import dev.odest.some.ui.components.ConfirmDialog
import dev.odest.some.ui.components.ContainerCorner
import dev.odest.some.ui.components.CoverCorner
import dev.odest.some.ui.components.EdgePadding
import dev.odest.some.ui.components.GroupGap
import dev.odest.some.ui.components.ItemGap
import dev.odest.some.ui.components.ListMaxWidth
import dev.odest.some.ui.components.RowLeadingGap
import dev.odest.some.ui.components.SegmentGap
import dev.odest.some.ui.components.SheetButtonHeight
import dev.odest.some.ui.components.isGranted
import dev.odest.some.ui.components.segmentedShape
import dev.odest.some.ui.library.LibraryAction
import dev.odest.some.ui.library.LibraryMenu
import dev.odest.some.ui.library.rememberMediaDelete
import dev.odest.some.ui.library.shareFile
import dev.odest.some.ui.settings.SettingsSwitch
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private val RowWidth = Modifier.widthIn(max = ListMaxWidth)

/** What the card has in it is as high whatever the recorder is at, so the list under it stays. */
private val CardContentHeight = PanelMinHeight - EdgePadding * 2
private val ChoiceHeight = 56.dp
private val DotSize = 12.dp

private const val MICROPHONE = Manifest.permission.RECORD_AUDIO

/** Only since Android 10 what other apps play can be recorded. */
private val canRecordSound = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q

/**
 * Records the screen: what is heard and the button that begins over the recordings that are there. Whether it is the whole
 * screen or a single app is chosen in Android's own dialog. It opens over the Tools tab.
 *
 * @param onPlay Called to play a recording.
 * @param onCut Called to open a recording in the tool that cuts.
 */
@Composable
internal fun RecorderScreen(
    bottomPadding: Dp,
    onBack: () -> Unit,
    onPlay: (Uri) -> Unit,
    onCut: (Uri) -> Unit,
) {
    val context = LocalContext.current
    val stage by Recorder.stage.collectAsStateWithLifecycle()
    // Counts how often they were looked for.
    var looks by remember { mutableIntStateOf(0) }
    LifecycleStartEffect(Unit) {
        looks++
        onStopOrDispose {}
    }
    val isIdle = stage == RecorderStage.Idle
    val recordings by produceState<List<LocalVideo>?>(null, looks, isIdle) { value = recordings(context) }
    val delete = rememberMediaDelete { looks++ }
    var chosen by remember { mutableStateOf<LocalVideo?>(null) }
    BackHandler { if (stage is RecorderStage.Counting) RecorderService.callOff(context) else onBack() }

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
        ToolHeader(stringResource(R.string.recorder_title), onBack)
        LazyColumn(
            contentPadding = PaddingValues(start = EdgePadding, top = EdgePadding, end = EdgePadding, bottom = EdgePadding + bottomPadding),
            verticalArrangement = Arrangement.spacedBy(SegmentGap),
            horizontalAlignment = Alignment.CenterHorizontally,
            modifier = Modifier.fillMaxSize(),
        ) {
            item(key = "recorder") { RecorderCard(stage, RowWidth) }
            val shown = recordings ?: return@LazyColumn
            if (shown.isEmpty()) {
                item(key = "empty") { Empty(RowWidth.padding(top = GroupGap - SegmentGap)) }
                return@LazyColumn
            }
            item(key = "recordings") {
                Column(RowWidth) {
                    Spacer(Modifier.height(GroupGap - SegmentGap * 2))
                    GroupHeader(stringResource(R.string.recorder_recordings))
                }
            }
            itemsIndexed(shown, key = { _, it -> it.id }) { index, recording ->
                PictureRow(
                    title = recording.title,
                    details = null,
                    shape = segmentedShape(index, shown.size),
                    picture = { FilePicture(recording.fileName.orEmpty(), recording.uri) },
                    titleLines = 2,
                    onClick = { onPlay(recording.uri) },
                    modifier = RowWidth.animateItem(),
                ) {
                    RowButton(Icons.Outlined.ContentCut, R.string.media_cut) { onCut(recording.uri) }
                    RowButton(Icons.Filled.MoreVert, R.string.options) { chosen = recording }
                }
            }
        }
    }

    chosen?.let { recording ->
        LibraryMenu(
            title = recording.title,
            subtitle = null,
            actions = listOf(
                LibraryAction(Icons.Outlined.Share, R.string.share) { context.shareFile(recording.uri, recording.title, "video/mp4") },
                LibraryAction(Icons.Outlined.Delete, R.string.delete) { delete(recording.uri, recording.title) },
            ),
            onDismiss = { chosen = null },
            art = { FilePicture(recording.fileName.orEmpty(), recording.uri) },
        )
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Empty(modifier: Modifier) = TransferPanel(
    title = stringResource(R.string.recorder_empty),
    message = null,
    modifier = modifier,
) { PanelSign(Icons.Outlined.RadioButtonChecked, MaterialShapes.Cookie12Sided) }

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun RowButton(icon: ImageVector, label: Int, onClick: () -> Unit) =
    FilledTonalIconButton(onClick = onClick, shapes = IconButtonDefaults.shapes()) { Icon(icon, contentDescription = stringResource(label)) }

/** What the recorder is at, and what can be done about it. */
@Composable
private fun RecorderCard(stage: RecorderStage, modifier: Modifier) {
    Surface(
        shape = RoundedCornerShape(ContainerCorner),
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = modifier.fillMaxWidth(),
    ) {
        AnimatedContent(stage, contentKey = { it::class }, label = "stage", modifier = Modifier.padding(EdgePadding)) { shown ->
            Column(
                verticalArrangement = Arrangement.SpaceBetween,
                horizontalAlignment = Alignment.CenterHorizontally,
                modifier = Modifier.fillMaxWidth().heightIn(min = CardContentHeight),
            ) {
                when (shown) {
                    RecorderStage.Idle -> Choices()
                    is RecorderStage.Counting -> Countdown(shown.seconds)
                    is RecorderStage.Recording -> Controls(shown.progress)
                    RecorderStage.Saving -> Saving()
                }
            }
        }
    }
}

/** Which sounds are recorded, over the button that begins. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Choices() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val settings = remember { AppSettings(context) }
    val sound by settings.recordsSound.collectAsStateWithLifecycle(initialValue = true)
    val microphone by settings.recordsMicrophone.collectAsStateWithLifecycle(initialValue = false)
    val withSound = sound && canRecordSound

    val consent = rememberLauncherForActivityResult(StartActivityForResult()) { result ->
        if (result.resultCode == Activity.RESULT_OK) RecorderService.begin(context, RecorderPlan(result, withSound, microphone))
    }
    val askForScreen = {
        consent.launch(context.getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent())
    }
    val askForMicrophone = rememberMicrophoneRequest()
    val permissions = rememberLauncherForActivityResult(RequestMultiplePermissions()) {
        // A notification isn't needed.
        if (Downloads.storagePermission?.let(context::isGranted) != false) askForScreen()
    }

    Column {
        if (canRecordSound) {
            Choice(
                icon = if (sound) Icons.AutoMirrored.Outlined.VolumeUp else Icons.AutoMirrored.Outlined.VolumeOff,
                label = R.string.recorder_sound,
                on = sound,
                onChange = { on -> if (on) askForMicrophone { scope.launch { settings.setRecordsSound(true) } } else scope.launch { settings.setRecordsSound(false) } },
            )
        }
        Choice(
            icon = if (microphone) Icons.Outlined.Mic else Icons.Outlined.MicOff,
            label = R.string.recorder_microphone,
            on = microphone,
            onChange = { on -> if (on) askForMicrophone { scope.launch { settings.setRecordsMicrophone(true) } } else scope.launch { settings.setRecordsMicrophone(false) } },
        )
    }
    Button(
        onClick = {
            val begin = {
                val missing = listOfNotNull(Downloads.storagePermission, Downloads.notificationPermission).filterNot(context::isGranted)
                if (missing.isEmpty()) askForScreen() else permissions.launch(missing.toTypedArray())
            }
            if (withSound || microphone) askForMicrophone(begin) else begin()
        },
        shapes = ButtonDefaults.shapes(),
        modifier = Modifier.fillMaxWidth().height(SheetButtonHeight),
    ) { ButtonContent(Icons.Outlined.RadioButtonChecked, R.string.recorder_start) }
}

/**
 * Asks for the microphone, which every sound needs, and goes on once it is allowed. Without it a dialog says why it is needed; it leads
 * to the app's settings, for Android doesn't ask again after it was refused twice.
 */
@Composable
private fun rememberMicrophoneRequest(): (then: () -> Unit) -> Unit {
    val context = LocalContext.current
    val activity = LocalActivity.current
    // Kept while the dialog is open, to go on from there.
    var waiting by remember { mutableStateOf<(() -> Unit)?>(null) }
    var isRefused by remember { mutableStateOf(false) }
    val request = rememberLauncherForActivityResult(RequestMultiplePermissions()) {
        if (context.isGranted(MICROPHONE)) waiting?.invoke() else isRefused = true
    }
    if (isRefused) {
        val canAsk = activity != null && ActivityCompat.shouldShowRequestPermissionRationale(activity, MICROPHONE)
        ConfirmDialog(
            icon = Icons.Outlined.Mic,
            title = stringResource(R.string.recorder_permission_title),
            message = stringResource(R.string.recorder_permission_message),
            confirmLabel = stringResource(if (canAsk) R.string.allow_access else R.string.open_settings),
            onConfirm = { if (canAsk) request.launch(arrayOf(MICROPHONE)) else context.openAppSettings() },
            onDismiss = { isRefused = false },
        )
    }
    return { then ->
        if (context.isGranted(MICROPHONE)) then() else {
            waiting = then
            request.launch(arrayOf(MICROPHONE))
        }
    }
}

private fun Context.openAppSettings() =
    startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:$packageName".toUri()))

/** A sound that is recorded while it is [on]. The whole row turns it on and off. */
@Composable
private fun Choice(icon: ImageVector, label: Int, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(RowLeadingGap),
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(CoverCorner))
            .toggleable(on, role = Role.Switch, onValueChange = onChange)
            .heightIn(min = ChoiceHeight)
            .padding(horizontal = ItemGap),
    ) {
        Icon(icon, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(stringResource(label), style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
        SettingsSwitch(on)
    }
}

@Composable
private fun ButtonContent(icon: ImageVector, label: Int) {
    Icon(icon, contentDescription = null, modifier = Modifier.size(ButtonDefaults.MediumIconSize))
    Text(stringResource(label), style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(start = ItemGap))
}

/** The room over the buttons. */
@Composable
private fun Display(content: @Composable () -> Unit) =
    Box(contentAlignment = Alignment.Center, modifier = Modifier.fillMaxWidth().height(CardContentHeight - SheetButtonHeight)) { content() }

/** The [seconds] until it begins. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Countdown(seconds: Int) {
    val context = LocalContext.current
    Display {
        Text(
            text = seconds.toString(),
            style = MaterialTheme.typography.displayLargeEmphasized,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        )
    }
    FilledTonalButton(
        onClick = { RecorderService.callOff(context) },
        shapes = ButtonDefaults.shapes(),
        modifier = Modifier.fillMaxWidth().height(SheetButtonHeight),
    ) { Text(stringResource(R.string.cancel), style = MaterialTheme.typography.titleMedium) }
}

/** How long the recording is, over what pauses and ends it. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Controls(progress: Progress) {
    val millis by produceState(progress.millisNow(), progress) {
        while (true) {
            value = progress.millisNow()
            if (progress.isPaused) break
            // Until the next second is full
            delay(1_000 - value % 1_000)
        }
    }
    Display {
        Row(horizontalArrangement = Arrangement.spacedBy(RowLeadingGap), verticalAlignment = Alignment.CenterVertically) {
            val color = if (progress.isPaused) MaterialTheme.colorScheme.outline else MaterialTheme.colorScheme.error
            Box(Modifier.size(DotSize).background(color, CircleShape))
            Text(
                text = DateUtils.formatElapsedTime(millis / 1_000),
                // Digits of one width, so the time stands still.
                style = MaterialTheme.typography.displayMediumEmphasized.copy(fontFeatureSettings = "tnum"),
            )
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(ItemGap)) {
        progress.microphone?.let { on ->
            ControlButton(
                icon = if (on) Icons.Outlined.Mic else Icons.Outlined.MicOff,
                label = if (on) R.string.recorder_microphone_off else R.string.recorder_microphone_on,
            ) { Recorder.setMicrophone(!on) }
        }
        if (progress.isPaused) {
            ControlButton(Icons.Filled.PlayArrow, R.string.recorder_resume, Recorder::resume)
        } else {
            ControlButton(Icons.Filled.Pause, R.string.recorder_pause, Recorder::pause)
        }
        StopButton()
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun RowScope.StopButton() = Button(
    onClick = Recorder::stop,
    shapes = ButtonDefaults.shapes(),
    modifier = Modifier.weight(1f).height(SheetButtonHeight),
) { ButtonContent(Icons.Filled.Stop, R.string.recorder_stop) }

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ControlButton(icon: ImageVector, label: Int, onClick: () -> Unit) = FilledTonalIconButton(
    onClick = onClick,
    shapes = IconButtonDefaults.shapes(),
    modifier = Modifier.size(IconButtonDefaults.mediumContainerSize()),
) { Icon(icon, contentDescription = stringResource(label), modifier = Modifier.size(IconButtonDefaults.mediumIconSize)) }

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Saving() {
    Display { LoadingIndicator() }
    Text(
        text = stringResource(R.string.recorder_saving),
        style = MaterialTheme.typography.titleMedium,
        modifier = Modifier.padding(bottom = RowLeadingGap),
    )
}
