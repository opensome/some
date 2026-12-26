package dev.odest.some.player

import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.session.DefaultMediaNotificationProvider
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import dev.odest.some.R

/**
 * Lets the open video play on while the app is away: it shows the media notification and keeps the
 * app running for as long as the video plays. The player itself belongs to [VideoViewModel], so a
 * video ends with the screen it was opened on.
 *
 * It isn't part of the music's service, as that one's controllers, such as the app's music player,
 * follow its only session.
 */
@OptIn(UnstableApi::class)
class VideoPlaybackService : MediaSessionService() {

    override fun onCreate() {
        super.onCreate()
        running = this
        setMediaNotificationProvider(
            DefaultMediaNotificationProvider.Builder(this)
                // The music's notification has the default one.
                .setNotificationId(NOTIFICATION_ID)
                .build()
                .apply { setSmallIcon(R.drawable.ic_notification) },
        )
    }

    // Only the app itself says what plays here.
    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        session?.let(::addSession)
        super.onStartCommand(intent, flags, startId)
        // There is no video to go on with once the app has ended.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        if (running === this) running = null
        super.onDestroy()
    }

    /** Takes the notification away and ends. */
    private fun end() {
        sessions.forEach(::removeSession)
        pauseAllPlayersAndStopSelf()
        stopForeground(STOP_FOREGROUND_REMOVE)
        getSystemService(NotificationManager::class.java).cancel(NOTIFICATION_ID)
    }

    companion object {
        private const val TAG = "VideoPlaybackService"
        private const val NOTIFICATION_ID = 1002

        /** The session of the video that is open. */
        private var session: MediaSession? = null

        private var running: VideoPlaybackService? = null

        /**
         * Looks after the video of [session] from now on. Called as it starts to play, while the app
         * is on screen: from the background Android wouldn't allow it.
         */
        fun start(context: Context, session: MediaSession) {
            this.session = session
            if (running?.isSessionAdded(session) == true) return
            try {
                context.startService(Intent(context, VideoPlaybackService::class.java))
            } catch (e: IllegalStateException) {
                // The video plays all the same, for as long as the app is on screen.
                Log.w(TAG, "Couldn't start", e)
            }
        }

        /** Leaves the video of [session] alone and takes its notification away. */
        fun stop(session: MediaSession) {
            if (this.session !== session) return
            this.session = null
            running?.end()
        }
    }
}
