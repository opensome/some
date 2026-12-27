package dev.odest.some.player

import android.app.Activity
import android.app.Application
import android.content.Intent
import androidx.activity.ComponentActivity
import androidx.lifecycle.ViewModelStore
import androidx.media3.common.C
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.odest.some.settings.AppSettings
import dev.odest.some.settings.VideoOnLeaving
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** How a video goes on while the app is away, without a sound. */
@RunWith(AndroidJUnit4::class)
class BackgroundVideoTest {

    private lateinit var activity: Activity

    /** Since Android 15 nothing may be heard of an app that has neither a screen nor a notification. */
    @Before
    fun openAScreen() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val empty = Intent(instrumentation.targetContext, ComponentActivity::class.java)
        activity = instrumentation.startActivitySync(empty.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    @After
    fun closeTheScreen() = activity.finish()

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
        videos.stop()
        assertFalse(videos.player.playWhenReady)
        assertEquals(OpenVideo.Status.READY, videos.video.value?.status)
    }

    @Test
    fun leavingPausesTheVideoIfThatWasPicked() = withVideo { videos ->
        val settings = AppSettings(InstrumentationRegistry.getInstrumentation().targetContext)
        val before = settings.videoOnLeaving.first()
        try {
            settings.setVideoOnLeaving(VideoOnLeaving.PAUSE)
            videos.until { videos.onLeaving.value == VideoOnLeaving.PAUSE }
            assertTrue(videos.isPlaying.value)
            videos.onAppHidden()
            assertFalse(videos.isPlaying.value)
            videos.onAppShown()
            assertFalse(videos.isPlaying.value)
        } finally {
            settings.setVideoOnLeaving(before)
        }
    }

    private companion object {
        /** An open film of ten minutes. */
        const val VIDEO = "aqz-KE-bpKQ"
    }
}
