package dev.odest.some

import android.app.PictureInPictureParams
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Rect
import android.os.Build
import android.util.Log
import android.util.Rational
import android.view.View
import android.view.inspector.WindowInspector
import androidx.activity.ComponentActivity
import androidx.annotation.OptIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toAndroidRect
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.roundToIntRect
import androidx.core.app.PictureInPictureParamsCompat
import androidx.core.pip.PictureInPictureDelegate
import androidx.core.pip.PictureInPictureDelegate.Event
import androidx.lifecycle.Lifecycle
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.compose.state.PresentationState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/** The app's [PictureInPicture], or null where there is none, as in a preview. */
val LocalPictureInPicture = staticCompositionLocalOf<PictureInPicture?> { null }

/**
 * Makes the app a small window over the others when it is left while a video plays.
 *
 * What can go into it says so with [isWanted], and the picture on screen with [source] and
 * [aspectRatio] where it is, so that it seems to shrink into the window.
 */
class PictureInPicture(private val activity: ComponentActivity) {

    // Devices with little memory have none.
    private val delegate =
        if (activity.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) {
            PictureInPictureDelegate(activity)
        } else {
            null
        }

    /** Whether the device has such windows. */
    val isAvailable = delegate != null

    /** Whether leaving the app turns it into the small window. */
    var isWanted by mutableStateOf(false)

    /** Where the picture is in the app's window. */
    var source by mutableStateOf<Rect?>(null)

    /** The picture's width to its height; null while it isn't known. */
    var aspectRatio by mutableStateOf<Rational?>(null)

    /** Whether the app is the small window, which only has room for the picture. */
    var isActive by mutableStateOf(activity.isInPictureInPictureMode)
        private set

    /** Whether the app is that window or, from Android 15 on, on its way there. */
    var isActiveOrEntering by mutableStateOf(isActive)
        private set

    /** Called when the user closes the small window, rather than going back to the app with it. */
    var onClosed: () -> Unit = {}

    /** The panels that were open over the app when it became the small window. */
    private var hiddenPanels = emptyList<View>()

    private val listener = object : PictureInPictureDelegate.OnPictureInPictureEventListener {
        override fun onPictureInPictureEvent(event: Event, config: Configuration?) {
            when (event) {
                Event.ENTER_ANIMATION_START -> isActiveOrEntering = true
                // It can also turn back on its way.
                Event.ENTER_ANIMATION_END -> isActiveOrEntering = activity.isInPictureInPictureMode
                Event.ENTERED -> {
                    isActive = true
                    isActiveOrEntering = true
                }
                Event.EXITED -> {
                    isActive = false
                    isActiveOrEntering = false
                    // Going back to the app starts it before this, and closing the window stops it.
                    if (!activity.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) onClosed()
                }
            }
            if (isActiveOrEntering) hidePanels() else showPanels()
        }
    }

    init {
        // Told at once: what the app is doing by then tells the two ways out of the window apart.
        delegate?.addOnPictureInPictureEventListener(Runnable::run, listener)
    }

    /** Keeps the system up to date on what to do once the app is left, which it does by itself. */
    suspend fun keepReady() {
        val delegate = delegate ?: return
        snapshotFlow {
            PictureInPictureParamsCompat.Builder()
                .setEnabled(isWanted)
                .setAspectRatio(aspectRatio)
                .setSourceRectHint(source)
                .setSeamlessResizeEnabled(true)
                .build()
        }.conflate().collect { params ->
            // Asks the system, which takes a moment.
            withContext(Dispatchers.Default) { delegate.setPictureInPictureParams(params) }
        }
    }

    /**
     * Leaves the app as going to the home screen does. Back would end it, and the video with it.
     * Without a small window, as where the user has turned it off, the video's sound goes on.
     */
    fun leave() {
        val entered = delegate != null && isWanted && try {
            // What is left out here stays as keepReady() has set it.
            activity.enterPictureInPictureMode(PictureInPictureParams.Builder().build())
        } catch (e: IllegalStateException) {
            Log.w("PictureInPicture", "Couldn't enter", e)
            false
        }
        if (!entered) activity.moveTaskToBack(true)
    }

    /**
     * Hides the menus and dialogs that are open, which have windows of their own and would cover the
     * picture. They are there again once the app is.
     */
    private fun hidePanels() {
        if (hiddenPanels.isNotEmpty() || Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
        hiddenPanels = WindowInspector.getGlobalWindowViews()
            .filter { it !== activity.window.decorView && it.visibility == View.VISIBLE }
            .onEach { it.visibility = View.GONE }
    }

    private fun showPanels() {
        hiddenPanels.forEach { it.visibility = View.VISIBLE }
        hiddenPanels = emptyList()
    }
}

/** Says that the video's picture is here, for [pictureInPicture] to shrink into the small window. */
fun Modifier.pictureInPictureSource(pictureInPicture: PictureInPicture?): Modifier =
    if (pictureInPicture == null) this else onGloballyPositioned { pictureInPicture.source = it.boundsInWindow().roundToIntRect().toAndroidRect() }

/** Gives the small window of [pictureInPicture] the shape of the video in [presentation]. */
@OptIn(UnstableApi::class)
@Composable
fun TellPictureShape(pictureInPicture: PictureInPicture, presentation: PresentationState) {
    val size = presentation.videoSizeDp
    LaunchedEffect(pictureInPicture, size) {
        if (size != null && size.width > 0f && size.height > 0f) {
            pictureInPicture.aspectRatio = Rational(size.width.roundToInt(), size.height.roundToInt())
        }
    }
}
