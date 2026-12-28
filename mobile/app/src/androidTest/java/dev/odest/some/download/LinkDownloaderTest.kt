package dev.odest.some.download

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.odest.some.core.LinkDownload
import dev.odest.some.core.LinkDownloader
import dev.odest.some.core.LinkFailure
import dev.odest.some.core.LinkFolders
import dev.odest.some.core.LinkStage
import dev.odest.some.core.PlaceException
import dev.odest.some.core.linksIn
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** The bridge to the core's downloader, against a server on the device itself. */
@RunWith(AndroidJUnit4::class)
class LinkDownloaderTest {

    private val folder = File(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir, "links-test")
    private val bytes = ByteArray(300_000) { (it % 251).toByte() }
    private val asked = CopyOnWriteArrayList<String>()
    private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))

    @Before
    fun serve() {
        folder.deleteRecursively()
        thread(isDaemon = true) {
            while (true) {
                val client = runCatching { server.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    client.use {
                        val lines = it.getInputStream().bufferedReader()
                        val path = lines.readLine().orEmpty().split(' ').getOrElse(1) { "" }
                        asked += path
                        while (!lines.readLine().isNullOrEmpty()) Unit
                        val list = list(path)?.encodeToByteArray()
                        val type = if (list != null) "application/vnd.apple.mpegurl" else "application/zip"
                        val body = list ?: bytes
                        val head = "HTTP/1.1 200 OK\r\nContent-Type: $type\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n"
                        // The other side may only want the beginning.
                        runCatching { it.getOutputStream().run { write(head.encodeToByteArray()); write(body); flush() } }
                    }
                }
            }
        }
    }

    /** The list at [path] of a video in three qualities, or of one of them. */
    private fun list(path: String): String? = when {
        path == "/video.m3u8" -> LINES.joinToString("\n", "#EXTM3U\n") {
            "#EXT-X-STREAM-INF:BANDWIDTH=${it * 1000},RESOLUTION=${it * 16 / 9}x$it\n$it.m3u8"
        }
        path.endsWith(".m3u8") -> "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\n${path.removeSuffix(".m3u8").drop(1)}.ts\n#EXT-X-ENDLIST"
        else -> null
    }

    @After
    fun clean() {
        server.close()
        folder.deleteRecursively()
    }

    private fun download(folders: LinkFolders): LinkDownload = LinkDownloader(folder.path, folders).use { downloader ->
        assertNull(downloader.add("not a link", null))
        val id = downloader.add("http://127.0.0.1:${server.localPort}/example.zip", 720)
        var state = downloader.state()
        while (state.downloads.none { it.id == id && it.hasEnded }) state = checkNotNull(downloader.stateAfter(state.count))
        downloader.finish()
        state.downloads.single()
    }

    @Test
    fun aFileIsPutWhereTheAppSays() {
        var came: ByteArray? = null
        val download = download(object : LinkFolders {
            override fun place(part: String, name: String, isMade: Boolean): String {
                assertEquals("example.zip", name)
                assertEquals(false, isMade)
                came = File(part).readBytes()
                return "content://example/1"
            }
        })
        assertEquals("content://example/1", (download.stage as LinkStage.Done).place)
        assertEquals("example.zip", download.name)
        assertArrayEquals(bytes, came)
    }

    @Test
    fun aFullPhoneIsSaid() {
        val download = download(object : LinkFolders {
            override fun place(part: String, name: String, isMade: Boolean): String = throw PlaceException.Full()
        })
        assertEquals(LinkFailure.FULL, (download.stage as LinkStage.Failed).failure)
    }

    @Test
    fun aVideoIsAskedAboutUnlessItsQualityIsSaid() {
        val folders = object : LinkFolders {
            override fun place(part: String, name: String, isMade: Boolean) = "content://example/1"
        }
        LinkDownloader(folder.path, folders).use { downloader ->
            fun until(lines: Int?, isThere: (LinkDownload) -> Boolean): LinkDownload {
                val id = downloader.add("http://127.0.0.1:${server.localPort}/video.m3u8", lines)
                var state = downloader.state()
                while (true) {
                    state.downloads.firstOrNull { it.id == id && isThere(it) }?.let { return it }
                    state = checkNotNull(downloader.stateAfter(state.count))
                }
            }
            val open = until(null) { it.stage is LinkStage.Choosing || it.hasEnded }
            assertEquals(LINES, open.qualities.map { it.lines })
            downloader.remove(open.id)

            asked.clear()
            // What comes is no video, which is only seen once it is there.
            assertTrue(until(900) { it.stage is LinkStage.Choosing || it.hasEnded }.stage is LinkStage.Failed)
            assertTrue("/720.ts" in asked)
            assertFalse("/1080.ts" in asked)
            downloader.finish()
        }
    }

    @Test
    fun linksAreFoundInWhatIsPasted() {
        assertEquals(listOf("https://example.com/a", "https://example.com/b"), linksIn("https://example.com/a\nexample.com/b"))
        assertEquals(emptyList<String>(), linksIn("two words"))
    }

    private companion object {
        val LINES = listOf(1080, 720, 480)
    }
}
