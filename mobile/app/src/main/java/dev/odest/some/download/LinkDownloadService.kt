package dev.odest.some.download

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import dev.odest.some.core.LinkStage
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * Keeps the app going while [LinkDownloads] has something on its way, with a notification that says how far
 * it is, also while the app is away or the screen is off.
 */
class LinkDownloadService : Service() {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var following: Job? = null
    private val awake by lazy { KeepAwake(this, "links") }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_PAUSE) LinkDownloads.pauseAll(this)
        val notifications = LinkNotifications(this)
        // Has to follow every start, even if there is nothing left to stay for.
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
        val going = LinkDownloads.state.value.downloads.filter { it.active }
        try {
            ServiceCompat.startForeground(this, LinkNotifications.PROGRESS_ID, notifications.progress(going), type)
        } catch (e: IllegalStateException) {
            // The app has left the screen just now, or Android's time for this is used up. What is on its way goes
            // on for as long as Android lets it, and otherwise the next time the app is opened.
            Log.w("Some", "The downloads can't stay in the foreground", e)
        }
        following?.cancel()
        following = scope.launch { follow(notifications, startId) }
        return START_NOT_STICKY
    }

    /** Shows how far the downloads are until none is left. What was started after [startId] follows them itself. */
    private suspend fun follow(notifications: LinkNotifications, startId: Int) {
        LinkDownloads.state
            .map { state -> state.downloads.filter { it.active } }
            .distinctUntilChanged()
            .conflate()
            .collect { going ->
                if (going.isEmpty()) {
                    if (stopSelfResult(startId)) ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
                } else {
                    // Without a connection the phone may sleep: there is nothing to do until it is back.
                    if (going.all { it.stage is LinkStage.Reconnecting }) awake.release() else awake.hold()
                    notifications.showProgress(going)
                    // Android leaves out updates that come faster.
                    delay(UpdateTime)
                }
            }
    }

    /** Since Android 15 it may stay for six hours a day while the app is away. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.i("Some", "The downloads have used up their time in the background")
        LinkDownloads.pauseAll(this)
        stopSelf()
    }

    override fun onDestroy() {
        scope.cancel()
        awake.release()
        super.onDestroy()
    }

    companion object {
        private const val ACTION_PAUSE = "dev.odest.some.action.PAUSE_LINKS"
        private val UpdateTime = 500.milliseconds

        /** Stays with the downloads that have just begun. */
        fun start(context: Context) = try {
            ContextCompat.startForegroundService(context, Intent(context, LinkDownloadService::class.java))
        } catch (e: IllegalStateException) {
            Log.w("Some", "The downloads go on without a service", e)
        }

        fun pauseIntent(context: Context): Intent =
            Intent(context, LinkDownloadService::class.java).setAction(ACTION_PAUSE)
    }
}
