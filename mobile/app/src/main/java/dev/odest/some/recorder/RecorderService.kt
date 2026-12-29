package dev.odest.some.recorder

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/**
 * Runs the [Recorder], which Android only lets record the screen from a service in the foreground. Its notification has
 * what is needed while another app is open.
 */
class RecorderService : Service() {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private val notifications by lazy { RecorderNotifications(this) }
    private var recording: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        scope.launch { Recorder.stage.collect { notifications.showStage(it) } }
        scope.launch { Recorder.news.collect { if (!Recorder.isAppShown) notifications.showNews(it) } }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_BEGIN -> begin(RecorderPlan(intent))
            ACTION_CALL_OFF -> recording?.cancel()
            ACTION_STOP -> Recorder.stop()
            ACTION_PAUSE -> Recorder.pause()
            ACTION_RESUME -> Recorder.resume()
            ACTION_MICROPHONE_ON -> Recorder.setMicrophone(true)
            ACTION_MICROPHONE_OFF -> Recorder.setMicrophone(false)
        }
        // A button of a notification that was still there
        if (recording == null) stopSelf()
        return START_NOT_STICKY
    }

    private fun begin(plan: RecorderPlan) {
        var type = 0
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) type = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
        // Without it the microphone is silent as soon as the app is away.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && plan.microphone) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        ServiceCompat.startForeground(this, RecorderNotifications.STAGE_ID, notifications.stage(Recorder.stage.value), type)
        if (recording != null) return
        notifications.forgetNews()
        recording = scope.launch {
            try {
                Recorder.record(this@RecorderService, plan)
            } finally {
                recording = null
                ServiceCompat.stopForeground(this@RecorderService, ServiceCompat.STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        private const val ACTION_BEGIN = "dev.odest.some.action.BEGIN_RECORDING"
        private const val ACTION_CALL_OFF = "dev.odest.some.action.CALL_OFF_RECORDING"
        const val ACTION_STOP = "dev.odest.some.action.STOP_RECORDING"
        const val ACTION_PAUSE = "dev.odest.some.action.PAUSE_RECORDING"
        const val ACTION_RESUME = "dev.odest.some.action.RESUME_RECORDING"
        const val ACTION_MICROPHONE_ON = "dev.odest.some.action.TURN_ON_MICROPHONE"
        const val ACTION_MICROPHONE_OFF = "dev.odest.some.action.TURN_OFF_MICROPHONE"

        /** Records what [plan] says, after a moment to get ready. */
        internal fun begin(context: Context, plan: RecorderPlan) = try {
            ContextCompat.startForegroundService(context, plan.putInto(intent(context, ACTION_BEGIN)))
        } catch (e: IllegalStateException) {
            Log.w("Recorder", "The app has left the screen too early", e)
        }

        /** Ends a recording that hasn't begun yet. */
        fun callOff(context: Context) {
            context.startService(intent(context, ACTION_CALL_OFF))
        }

        fun intent(context: Context, action: String): Intent = Intent(context, RecorderService::class.java).setAction(action)
    }
}
