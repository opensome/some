package dev.odest.some.download

import android.content.Context
import android.system.ErrnoException
import android.system.OsConstants
import android.util.Log
import dev.odest.some.core.LinkDownload
import dev.odest.some.core.LinkDownloader
import dev.odest.some.core.LinkFolders
import dev.odest.some.core.LinkStage
import dev.odest.some.core.LinkState
import dev.odest.some.core.PlaceException
import dev.odest.some.settings.AppSettings
import dev.odest.some.transfer.mimeType
import dev.odest.some.transfer.sharedFolder
import java.io.File
import java.io.FileOutputStream
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

/**
 * Files and videos of any site, downloaded by their links. Videos and songs of YouTube are [Downloads].
 *
 * The core does all of it and keeps what has come, so a lost connection or an end of the app costs nothing.
 * [LinkDownloadService] keeps the app going while something is on its way.
 */
internal object LinkDownloads {

    /** The calls of the core can wait for a file to be written. */
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private val _state = MutableStateFlow(LinkState(0, emptyList()))

    /** What there is to show, the newest first. */
    val state: StateFlow<LinkState> = _state.asStateFlow()

    private val _wanted = MutableStateFlow<Set<String>>(emptySet())

    /** The ids of those the user has just added, and is asked about if they are videos, unless Settings has the answer. */
    val wanted: StateFlow<Set<String>> = _wanted.asStateFlow()

    /** Whether the page of the downloads is in sight, which says itself how they end. */
    @Volatile
    var isShown = false

    private var downloader: LinkDownloader? = null

    /** What there is to download, and what has come of it. Not backed up, as it is of no use elsewhere. */
    private fun folder(context: Context) = File(context.noBackupFilesDir, "links")

    /** The app is on screen: what was on its way when it ended goes on. */
    fun appShown(context: Context) {
        val app = context.applicationContext
        scope.launch {
            if (folder(app).list().orEmpty().any { it.endsWith(".json") }) open(app)
        }
    }

    /** The one there is, which is made when it is first needed. */
    @Synchronized
    private fun open(app: Context): LinkDownloader = downloader ?: LinkDownloader(folder(app).path, Folders(app)).also {
        downloader = it
        scope.launch { watch(app, it) }
    }

    /** Keeps [state] as the core has it. */
    private fun watch(app: Context, downloader: LinkDownloader) {
        var next: LinkState? = downloader.state()
        while (next != null) {
            publish(app, next)
            next = downloader.stateAfter(next.count)
        }
    }

    private fun publish(app: Context, next: LinkState) {
        val before = _state.value.downloads.associateBy { it.id }
        _state.value = next
        val stages = next.downloads.associate { it.id to it.stage }
        // One that was just added isn't in a state from before it yet.
        _wanted.update { wanted ->
            wanted.filterTo(HashSet()) { id -> stages[id].let { it == null || it is LinkStage.Looking || it is LinkStage.Choosing } }
        }
        val isGoing = next.downloads.any { it.active }
        if (isGoing && before.values.none { it.active }) LinkDownloadService.start(app)
        if (isShown) return
        next.downloads.filter { it.hasEnded && before[it.id]?.active == true }.forEach { LinkNotifications(app).showEnded(it) }
    }

    /** Downloads what is at [url]. For a video Settings says in which quality, or that the user is asked. */
    fun add(context: Context, url: String) {
        val settings = AppSettings(context)
        call(context) { downloader ->
            if (settings.asksDownloadQuality.first()) {
                downloader.add(url, lines = null)?.let { id -> _wanted.update { it + id } }
            } else {
                downloader.add(url, settings.downloadQuality.first())
            }
        }
    }

    /** Downloads the video [id] as it was chosen: its name, and the places of its quality and of that one's sound. */
    fun choose(context: Context, id: String, name: String, quality: Int, sound: Int, onlySound: Boolean) =
        call(context) { it.choose(id, name, quality, sound, onlySound) }

    fun pause(context: Context, id: String) = call(context) { it.pause(id) }

    fun resume(context: Context, id: String) = call(context) { it.resume(id) }

    /** Leaves the downloads [ids] out. What has come of them is deleted, unless all of it was there. */
    fun remove(context: Context, ids: List<String>) = call(context) { ids.forEach(it::remove) }

    /** The video [id] was seen. The user is only asked about it again after tapping it. */
    fun asked(id: String) = _wanted.update { it - id }

    /** Pauses all that goes on. */
    fun pauseAll(context: Context) = call(context) { downloader ->
        state.value.downloads.filter { it.active }.forEach { downloader.pause(it.id) }
    }

    private fun call(context: Context, act: suspend (LinkDownloader) -> Unit) {
        val app = context.applicationContext
        scope.launch { act(open(app)) }
    }

    /** Puts what has come among the files of the phone. The core calls it on a thread of its own. */
    private class Folders(private val app: Context) : LinkFolders {
        override fun place(part: String, name: String, isMade: Boolean): String {
            // Other files end so, too, but what was put together here is a video.
            val type = if (isMade && name.endsWith(".ts")) "video/mp2ts" else mimeType(name)
            return try {
                val uri = runBlocking {
                    saveFile(app, sharedFolder(type), fileName(name), type) { file ->
                        File(part).inputStream().use { it.copyTo(FileOutputStream(file.fileDescriptor), COPY_BUFFER) }
                    }
                }
                uri?.toString().orEmpty()
            } catch (e: Exception) {
                // Including what MediaStore throws for a name or a kind it doesn't want
                Log.w("Some", "A download wasn't saved", e)
                val isFull = generateSequence<Throwable>(e) { it.cause }.any { (it as? ErrnoException)?.errno == OsConstants.ENOSPC }
                throw if (isFull) PlaceException.Full() else PlaceException.Unwritable(e.toString())
            }
        }
    }

    private const val COPY_BUFFER = 1 shl 20
}

/** Whether this is over, however it ended. */
internal val LinkDownload.hasEnded: Boolean
    get() = stage is LinkStage.Done || stage is LinkStage.Failed
