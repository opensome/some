package dev.odest.some.recorder

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.ImageReader
import android.media.MediaCodec
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import android.os.StatFs
import android.os.SystemClock
import android.util.DisplayMetrics
import android.util.Log
import android.util.Size
import android.view.Display
import android.view.Surface
import android.view.WindowManager
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.android.asCoroutineDispatcher
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

private const val TAG = "Recorder"

/** How long after it was heard a sound is waited for. Some microphones are far behind. */
private const val LATE_MICROS = 200_000L

/** How often what is heard goes into the file. */
private val Tick = 20.milliseconds

/** How long an encoder may take for what it still has once nothing follows. */
private val EndTime = 5.seconds

/** How long Android may take to say how large the app is that is recorded. */
private val SizeTime = 1.seconds

/** What is left of the storage when a recording ends, for the phone to go on working. */
private const val SPACE_LEFT = 200_000_000L

/** Why a recording ended that wasn't called off. */
internal enum class End {
    /** The user, or Android on their behalf, as when the screen is locked. */
    STOPPED,
    FULL,

    /** Something went wrong, but there is a video of what was before. */
    BROKEN,
}

/** How far a recording is: [millis] of it at [at], of [SystemClock.elapsedRealtime]. */
internal data class Progress(val millis: Long, val at: Long, val isPaused: Boolean, val microphone: Boolean?) {

    fun millisNow(): Long = if (isPaused) millis else millis + SystemClock.elapsedRealtime() - at
}

/** Whether there is so little room that a recording can't begin, or has to end. */
internal fun isStorageFull(): Boolean = StatFs(Environment.getExternalStorageDirectory().path).availableBytes < SPACE_LEFT

/**
 * One recording of what [projection] shows. Everything of it happens on a thread of its own, one thing after the
 * other: the encoders and Android report there, and the sound is mixed there.
 *
 * @param withSound Whether what the device plays is recorded.
 * @param withMicrophone Whether the user is.
 * @param onProgress Called when it begins, pauses or goes on, or the microphone is turned on or off.
 * @param onEnd Called once nothing more is recorded, while the end is being written.
 */
internal class ScreenRecording(
    private val context: Context,
    private val projection: MediaProjection,
    private val withSound: Boolean,
    private val withMicrophone: Boolean,
    private val onProgress: (Progress) -> Unit,
    private val onEnd: () -> Unit,
) {
    private val thread = HandlerThread("recorder").apply { start() }
    private val handler = Handler(thread.looper)
    private val end = CompletableDeferred<End>()

    /** The moment that everything is counted from, in microseconds of [System.nanoTime]. */
    private val origin = System.nanoTime() / 1_000
    private val timeline = Timeline()

    /** How many samples of sound are in the file. */
    private var written = 0L
    private var pictures: Output? = null
    private var sounds: Output? = null
    private var pictureEncoder: PictureEncoder? = null
    private var soundEncoder: SoundEncoder? = null
    private var display: VirtualDisplay? = null
    private var nowhere: ImageReader? = null
    private var device: SoundSource? = null
    private var microphone: SoundSource? = null
    private var isMicrophoneOn = true

    private fun now() = samplesIn(System.nanoTime() / 1_000 - origin)

    fun stop() {
        end.complete(End.STOPPED)
    }

    fun pause() = change { now ->
        if (!timeline.isRunning) return@change
        timeline.pause(now)
        pictureEncoder?.suspend(true)
        display?.surface = null
    }

    /** Goes on. What the screen shows by now is drawn anew, even if it stands still. */
    fun resume() = change { now ->
        if (timeline.isRunning) return@change
        timeline.run(now)
        pictureEncoder?.suspend(false)
        display?.surface = pictureEncoder?.surface
    }

    fun setMicrophone(on: Boolean) = change { isMicrophoneOn = on }

    private fun change(change: (now: Long) -> Unit) {
        handler.post {
            if (!timeline.hasBegun || end.isCompleted) return@post
            attempt(pictures) { change(now()) }
            tell()
        }
    }

    private fun tell() = onProgress(
        Progress(
            millis = microsOf(timeline.length(now())) / 1_000,
            at = SystemClock.elapsedRealtime(),
            isPaused = !timeline.isRunning,
            microphone = microphone?.let { isMicrophoneOn },
        ),
    )

    /**
     * Records into [out] until it is stopped, and says why it ended. Cancelling it calls it off.
     *
     * @throws IOException if there is no video.
     */
    suspend fun record(out: ParcelFileDescriptor): End = try {
        withContext(handler.asCoroutineDispatcher()) { recordHere(out) }
    } finally {
        thread.quitSafely()
    }

    private suspend fun recordHere(out: ParcelFileDescriptor): End = coroutineScope {
        projection.registerCallback(watcher, handler)
        val file = VideoFile(out)
        try {
            openPictures(file)
            openSounds(file)
            val mixing = launch { while (true) { mix(until = now() - samplesIn(LATE_MICROS)); delay(Tick) } }
            val watching = launch { while (!isStorageFull()) delay(1.seconds); end.complete(End.FULL) }
            val reason = end.await()
            onEnd()
            watching.cancel()
            finish(file, mixing::cancelAndJoin)
            reason
        } finally {
            release()
        }
    }

    private suspend fun openPictures(file: VideoFile) {
        val output = Output(file.Track()) { info ->
            val at = samplesIn(info.presentationTimeUs - origin)
            // The recording begins with the first picture, so there is one from its start on.
            if (!timeline.hasBegun) {
                timeline.run(at)
                tell()
            }
            microsOf(timeline.length(at))
        }.also { pictures = it }
        val (screen, density) = screen()
        val size = if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) screen else measure(screen, density)
        val encoder = PictureEncoder.open(size, output, handler).also { pictureEncoder = it }
        val shape = encoder.shape
        val display = display
        if (display == null) {
            this.display = show(Size(shape.width, shape.height), density, encoder.surface)
        } else {
            display.resize(shape.width, shape.height, density)
            display.surface = encoder.surface
            nowhere?.close()
            nowhere = null
        }
    }

    /**
     * How large what is recorded is, which may be a single app with a part of the [screen]. Android only says so once it
     * is shown, and it can be shown only once, so it is shown [nowhere] first and goes on with another surface.
     */
    private suspend fun measure(screen: Size, density: Int): Size {
        val nowhere = ImageReader.newInstance(screen.width, screen.height, PixelFormat.RGBA_8888, 2).also { nowhere = it }
        nowhere.setOnImageAvailableListener({ it.acquireLatestImage()?.close() }, handler)
        display = show(screen, density, nowhere.surface)
        return withTimeoutOrNull(SizeTime) { captured.await() } ?: screen
    }

    private val captured = CompletableDeferred<Size>()

    private val watcher = object : MediaProjection.Callback() {
        override fun onStop() {
            end.complete(End.STOPPED)
        }

        // Only the first one counts: the video keeps its size, and Android fits in what is shown later.
        override fun onCapturedContentResize(width: Int, height: Int) {
            captured.complete(Size(width, height))
        }
    }

    private fun show(size: Size, density: Int, surface: Surface): VirtualDisplay = projection.createVirtualDisplay(
        "Some", size.width, size.height, density, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, surface, null, handler,
    ) ?: throw IOException("The screen can't be shown")

    /** The size of the whole screen, as it is turned now, and how many pixels an inch has. */
    private fun screen(): Pair<Size, Int> {
        val display = context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            val metrics = DisplayMetrics()
            @Suppress("DEPRECATION")
            display.getRealMetrics(metrics)
            return Size(metrics.widthPixels, metrics.heightPixels) to metrics.densityDpi
        }
        val window = context.createDisplayContext(display).createWindowContext(WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY, null)
        val bounds = window.getSystemService(WindowManager::class.java).maximumWindowMetrics.bounds
        return Size(bounds.width(), bounds.height()) to window.resources.configuration.densityDpi
    }

    // The permission is asked for before, or the choices are off.
    @SuppressLint("MissingPermission")
    private fun openSounds(file: VideoFile) {
        if (withSound && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) device = SoundSource.ofDevice(projection)
        if (withMicrophone) microphone = SoundSource.ofMicrophone(context, withDevice = device != null)
        if (device == null && microphone == null) return
        val output = Output(file.Track()) { it.presentationTimeUs }.also { sounds = it }
        soundEncoder = SoundEncoder.open(output, handler)
        // It wasn't known when the recording began.
        if (timeline.hasBegun) tell()
    }

    private val block = FloatArray(SoundEncoder.BLOCK * EARS)

    /**
     * Gives the encoder what was heard before [until], in whole blocks, or all of it at the [isLast] time. Where nothing was
     * heard it is silent.
     */
    private fun mix(until: Long, isLast: Boolean = false) = attempt(sounds) {
        val encoder = soundEncoder ?: return
        val sources = listOfNotNull(device, microphone)
        sources.forEach { it.listen(origin) }
        while (encoder.isReady) {
            val range = timeline.next(written, until) ?: break
            val size = (range.last - range.first + 1).coerceAtMost(SoundEncoder.BLOCK.toLong()).toInt()
            // More of it follows, unless it pauses there.
            if (size < SoundEncoder.BLOCK && !isLast && range.last + 1 == until) return
            val part = range.first until range.first + size
            block.fill(0f)
            device?.track?.mixInto(part, block)
            microphone?.track?.run { if (isMicrophoneOn) mixInto(part, block) else forget(part.last + 1) }
            encoder.put(block, size, written)
            written += size
        }
        // What is heard in a pause belongs nowhere.
        if (!timeline.isRunning && timeline.next(written, until) == null) sources.forEach { it.track.forget(until) }
    }

    /** Does [work] with the encoder of [output]. If it fails, the recording ends with what there is, as when the encoder says so. */
    private inline fun attempt(output: Output?, work: () -> Unit) {
        if (output?.ended?.isCompleted == true) return
        try {
            work()
        } catch (e: IllegalStateException) {
            // Also what a codec throws of its own, such as when Android has taken it for another app
            Log.w(TAG, "An encoder doesn't go on", e)
            end.complete(End.BROKEN)
            output?.ended?.complete(Unit)
        }
    }

    /** Has everything that was seen and heard until now written, and closes the [file]. */
    private suspend fun finish(file: VideoFile, stopMixing: suspend () -> Unit) {
        timeline.pause(now())
        display?.surface = null
        val pictures = pictures
        if (pictures == null || !timeline.hasBegun) throw IOException("Nothing was recorded")
        attempt(pictures) { pictureEncoder?.codec?.signalEndOfInputStream() }
        val sound = soundEncoder
        if (sound != null && sounds?.ended?.isCompleted == false) {
            delay(LATE_MICROS / 1_000)
            stopMixing()
            withTimeoutOrNull(EndTime) {
                val length = timeline.length(now())
                while (written < length && sounds?.ended?.isCompleted == false) {
                    mix(until = now(), isLast = true)
                    delay(Tick)
                }
                if (sounds?.ended?.isCompleted == true) return@withTimeoutOrNull
                while (!sound.isReady) delay(Tick)
                attempt(sounds) { sound.end(written) }
                sounds?.ended?.await()
            } ?: Log.w(TAG, "The last of the sound is missing")
        } else {
            stopMixing()
        }
        withTimeoutOrNull(EndTime) { pictures.ended.await() } ?: Log.w(TAG, "The last of the pictures are missing")
        val length = microsOf(timeline.length(now()))
        try {
            pictures.track.end(length)
            sounds?.track?.end(length)
            file.close()
        } catch (e: IOException) {
            // It can still be played as far as it was written before.
            Log.w(TAG, "The end of a recording couldn't be written", e)
        }
    }

    private fun release() {
        projection.unregisterCallback(watcher)
        display?.release()
        nowhere?.close()
        pictureEncoder?.release()
        soundEncoder?.release()
        device?.release()
        microphone?.release()
        projection.stop()
    }

    /**
     * What an encoder makes, on its way into the [track].
     *
     * @param place At which microsecond of the file something belongs.
     */
    private inner class Output(val track: VideoFile.Track, private val place: (MediaCodec.BufferInfo) -> Long) : MediaCodec.Callback() {

        /** Once all that it got is there. */
        val ended = CompletableDeferred<Unit>()

        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) = Unit

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) = track.begin(format)

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            // What the format says already comes again as a buffer.
            if (info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                try {
                    track.put(codec.getOutputBuffer(index)!!, info, place(info))
                } catch (e: IOException) {
                    Log.w(TAG, "A recording can't be written on", e)
                    end.complete(if (isStorageFull()) End.FULL else End.BROKEN)
                }
            }
            codec.releaseOutputBuffer(index, false)
            if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) ended.complete(Unit)
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
            Log.w(TAG, "An encoder failed", e)
            end.complete(End.BROKEN)
            ended.complete(Unit)
        }
    }
}
