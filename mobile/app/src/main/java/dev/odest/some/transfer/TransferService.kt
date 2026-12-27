package dev.odest.some.transfer

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import dev.odest.some.download.KeepAwake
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
 * Keeps the app going while files move, with a notification that says how far they are, also while
 * it is away or the screen is off. It ends with the last transfer.
 */
class TransferService : Service() {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var following: Job? = null
    private val awake by lazy { KeepAwake(this, "transfer") }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val moving = moving()
        if (intent?.action == ACTION_STOP) moving.forEach { Transfers.stop(it.id) }
        val notifications = TransferNotifications(this)
        // Has to follow every start, even if there is nothing left to stay for.
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE else 0
        try {
            ServiceCompat.startForeground(this, TransferNotifications.PROGRESS_ID, notifications.progress(moving), type)
        } catch (e: IllegalStateException) {
            // The app has left the screen just now. The files go on for as long as Android lets them.
            Log.w("Some", "The transfer can't stay in the foreground", e)
        }
        awake.hold()
        following?.cancel()
        following = scope.launch { follow(notifications, startId) }
        return START_NOT_STICKY
    }

    private fun moving() = Transfers.state.value.transfers.filterNot { it.hasEnded }

    /** Shows how far the transfers are until none is left. What was started after [startId] follows them itself. */
    private suspend fun follow(notifications: TransferNotifications, startId: Int) {
        Transfers.state
            .map { state -> state.transfers.filterNot { it.hasEnded } }
            .distinctUntilChanged()
            .conflate()
            .collect { moving ->
                if (moving.isEmpty()) {
                    if (stopSelfResult(startId)) ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
                } else {
                    notifications.showProgress(moving)
                    // Android leaves out updates that come faster.
                    delay(UpdateTime)
                }
            }
    }

    override fun onDestroy() {
        scope.cancel()
        awake.release()
        super.onDestroy()
    }

    companion object {
        private const val ACTION_STOP = "dev.odest.some.action.STOP_TRANSFERS"
        private val UpdateTime = 500.milliseconds

        /** Stays with the transfer that has just begun. */
        fun start(context: Context) = try {
            ContextCompat.startForegroundService(context, Intent(context, TransferService::class.java))
        } catch (e: IllegalStateException) {
            Log.w("Some", "The transfer goes on without a service", e)
        }

        fun stopIntent(context: Context): Intent =
            Intent(context, TransferService::class.java).setAction(ACTION_STOP)
    }
}
