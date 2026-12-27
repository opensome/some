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
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** The bridge to the core's downloader, against a server on the device itself. */
@RunWith(AndroidJUnit4::class)
class LinkDownloaderTest {

    private val folder = File(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir, "links-test")
    private val bytes = ByteArray(300_000) { (it % 251).toByte() }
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
                        while (!lines.readLine().isNullOrEmpty()) Unit
                        val head = "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
                        // The other side may only want the beginning.
                        runCatching { it.getOutputStream().run { write(head.encodeToByteArray()); write(bytes); flush() } }
                    }
                }
            }
        }
    }

    @After
    fun clean() {
        server.close()
        folder.deleteRecursively()
    }

    private fun download(folders: LinkFolders): LinkDownload = LinkDownloader(folder.path, folders).use { downloader ->
        assertNull(downloader.add("not a link"))
        val id = downloader.add("http://127.0.0.1:${server.localPort}/example.zip")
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
    fun linksAreFoundInWhatIsPasted() {
        assertEquals(listOf("https://example.com/a", "https://example.com/b"), linksIn("https://example.com/a\nexample.com/b"))
        assertEquals(emptyList<String>(), linksIn("two words"))
    }
}
