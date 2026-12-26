package dev.odest.some.player

import android.app.Application
import androidx.lifecycle.ViewModelStore
import androidx.media3.common.C
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** How a video goes on while the app is away, without a sound. */
@RunWith(AndroidJUnit4::class)
class BackgroundVideoTest {

    private fun withVideo(test: suspend (VideoViewModel) -> Unit) = runBlocking(Dispatchers.Main) {
        val application = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as Application
        val videos = VideoViewModel(application)
        val store = ViewModelStore().apply { put("videos", videos) }
        try {
            videos.player.volume = 0f
            videos.open(VideoSource.YouTube("https://www.youtube.com/watch?v=$VIDEO", title = null, isLive = false))
            test(videos)
        } finally {
            store.clear()
        }
    }

    private suspend fun VideoViewModel.untilLoaded() = withTimeout(30_000) {
        video.first { it?.status == OpenVideo.Status.READY }
    }

    private suspend fun VideoViewModel.until(what: () -> Boolean) = withTimeout(30_000) {
        while (!what()) delay(100)
    }

    @Test
    fun onlyTheSoundGoesOnOutOfSight() = withVideo { videos ->
        videos.untilLoaded()
        videos.until { videos.player.isPlaying && videos.player.currentTracks.isTypeSelected(C.TRACK_TYPE_VIDEO) }

        videos.onAppHidden()
        videos.until { !videos.player.currentTracks.isTypeSelected(C.TRACK_TYPE_VIDEO) }
        val from = videos.player.currentPosition
        videos.until { videos.player.currentPosition >= from + 2_000 }
        assertTrue(videos.isPlaying.value)

        videos.onAppShown()
        videos.until { videos.player.currentTracks.isTypeSelected(C.TRACK_TYPE_VIDEO) }
        videos.until { videos.player.isPlaying }
    }

    @Test
    fun aVideoPausedWhileItLoadsStaysPaused() = withVideo { videos ->
        assertTrue(videos.isPlaying.value)
        videos.pause()
        assertFalse(videos.isPlaying.value)
        videos.untilLoaded()
        assertFalse(videos.player.playWhenReady)
        assertFalse(videos.isPlaying.value)
    }

    @Test
    fun closingTheSmallWindowPausesTheVideoAndKeepsItOpen() = withVideo { videos ->
        videos.untilLoaded()
        videos.until { videos.player.isPlaying }
        videos.stopWithWindow()
        assertFalse(videos.player.playWhenReady)
        assertEquals(OpenVideo.Status.READY, videos.video.value?.status)
    }

    private companion object {
        /** An open film of ten minutes. */
        const val VIDEO = "aqz-KE-bpKQ"
    }
}
