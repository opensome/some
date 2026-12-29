package dev.odest.some.recorder

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.media.projection.MediaProjectionManager
import android.text.format.DateFormat
import android.util.Log
import androidx.activity.result.ActivityResult
import androidx.annotation.StringRes
import androidx.core.content.IntentCompat
import dev.odest.some.R
import dev.odest.some.download.MediaKind
import dev.odest.some.download.fileName
import dev.odest.some.download.saveFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException
import java.util.Date
import java.util.Locale
import kotlin.time.Duration.Companion.seconds

private const val TAG = "Recorder"

/** How many seconds there are to get ready, unless the app is left sooner. */
private const val COUNT = 3

/** How long the app may take to get out of the way. */
private val LeavingTime = 1.5.seconds

/** What the recorder is at. */
internal sealed interface RecorderStage {
    data object Idle : RecorderStage

    /** The recording begins in [seconds]. */
    data class Counting(val seconds: Int) : RecorderStage
    data class Recording(val progress: Progress) : RecorderStage

    /** The end of the video is being written. */
    data object Saving : RecorderStage
}

/** What came of a recording that wasn't called off. */
internal class RecorderNews(@param:StringRes val text: Int, val hasFailed: Boolean)

/** What is recorded: the screen or the app that the user has picked in Android's own dialog, and which sounds. */
internal class RecorderPlan(val consent: ActivityResult, val sound: Boolean, val microphone: Boolean) {

    constructor(intent: Intent) : this(
        consent = ActivityResult(Activity.RESULT_OK, IntentCompat.getParcelableExtra(intent, CONSENT, Intent::class.java)),
        sound = intent.getBooleanExtra(SOUND, false),
        microphone = intent.getBooleanExtra(MICROPHONE, false),
    )

    fun putInto(intent: Intent): Intent = intent
        .putExtra(CONSENT, consent.data)
        .putExtra(SOUND, sound)
        .putExtra(MICROPHONE, microphone)

    private companion object {
        const val CONSENT = "consent"
        const val SOUND = "sound"
        const val MICROPHONE = "microphone"
    }
}

/**
 * Records the screen, one video at a time. [RecorderService] runs it, so it goes on while the app is away; what
 * tells it something is the page of the tool and the notification.
 */
internal object Recorder {

    private val _stage = MutableStateFlow<RecorderStage>(RecorderStage.Idle)
    val stage: StateFlow<RecorderStage> = _stage.asStateFlow()

    private val _news = MutableSharedFlow<RecorderNews>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    /** How recordings ended. */
    val news: SharedFlow<RecorderNews> = _news.asSharedFlow()

    private val _leaving = MutableSharedFlow<Unit>(extraBufferCapacity = 1)

    /** Asks the app's screen to get out of the way, as nobody wants to see it in the recording. */
    val leaving: SharedFlow<Unit> = _leaving.asSharedFlow()

    /** Whether the app's screen can be seen, which [MainActivity][dev.odest.some.MainActivity] keeps. */
    var isAppShown = false
        set(shown) {
            field = shown
            if (!shown) left?.complete(Unit)
        }

    /** Done once the app isn't in the way anymore, while a recording is about to begin. */
    private var left: CompletableDeferred<Unit>? = null
    private var recording: ScreenRecording? = null

    /** Records what [plan] says, until it is stopped. Cancelling it calls it off and leaves nothing behind. */
    suspend fun record(context: Context, plan: RecorderPlan) {
        val news = try {
            countDown()
            if (isStorageFull()) RecorderNews(R.string.storage_full, hasFailed = true) else when (save(context, plan)) {
                End.STOPPED -> RecorderNews(R.string.recorder_saved, hasFailed = false)
                End.FULL -> RecorderNews(R.string.recorder_stopped_full, hasFailed = true)
                End.BROKEN -> RecorderNews(R.string.recorder_stopped_broken, hasFailed = true)
            }
        } catch (e: IOException) {
            Log.w(TAG, "Nothing was recorded", e)
            RecorderNews(R.string.recorder_failed, hasFailed = true)
        } catch (e: CancellationException) {
            throw e
        } catch (e: IllegalStateException) {
            // What codecs throw, and Android if it doesn't let the screen be shown.
            Log.w(TAG, "Nothing could be recorded", e)
            RecorderNews(R.string.recorder_failed, hasFailed = true)
        } catch (e: SecurityException) {
            // The user has taken their consent back by now.
            Log.w(TAG, "The screen can't be recorded anymore", e)
            RecorderNews(R.string.recorder_failed, hasFailed = true)
        } finally {
            recording = null
            _stage.value = RecorderStage.Idle
        }
        _news.emit(news)
    }

    /**
     * Gives the user a moment, then has the app get out of the way. If it already is, as when a single app was picked,
     * which opens at once, it begins at once.
     */
    private suspend fun countDown() {
        if (!isAppShown) return
        val gone = CompletableDeferred<Unit>().also { left = it }
        try {
            for (seconds in COUNT downTo 1) {
                _stage.value = RecorderStage.Counting(seconds)
                if (withTimeoutOrNull(1.seconds) { gone.await() } != null) return
            }
            _leaving.emit(Unit)
            withTimeoutOrNull(LeavingTime) { gone.await() }
        } finally {
            left = null
        }
    }

    private suspend fun save(context: Context, plan: RecorderPlan): End {
        val name = fileName(context.getString(R.string.recorder_file_name, dateAndTime()))
        var end = End.STOPPED
        saveFile(context, MediaKind.VIDEO.folder, "$name.${MediaKind.VIDEO.extension}", MediaKind.VIDEO.mimeType, within = RECORDINGS) { out ->
            val manager = context.getSystemService(MediaProjectionManager::class.java)
            val projection = plan.consent.data?.let { manager.getMediaProjection(plan.consent.resultCode, it) }
                ?: throw IOException("The screen can't be recorded")
            val recording = ScreenRecording(
                context = context.applicationContext,
                projection = projection,
                withSound = plan.sound,
                withMicrophone = plan.microphone,
                onProgress = { _stage.value = RecorderStage.Recording(it) },
                onEnd = { _stage.value = RecorderStage.Saving },
            ).also { recording = it }
            end = recording.record(out)
        }
        return end
    }

    fun stop() {
        recording?.stop()
    }

    fun pause() {
        recording?.pause()
    }

    fun resume() {
        recording?.resume()
    }

    fun setMicrophone(on: Boolean) {
        recording?.setMicrophone(on)
    }
}

/** The folder in the one for videos that recordings are in. */
internal const val RECORDINGS = "Screen recordings"

/** Now, as it is written where the user lives, without what a file's name can't have. */
private fun dateAndTime(): String {
    val now = Date()
    fun of(parts: String) = DateFormat.format(DateFormat.getBestDateTimePattern(Locale.getDefault(), parts), now)
    return "${of("yyyyMMdd")} ${DateFormat.format("HH:mm", now)}".replace(Regex("[/:]"), ".")
}
