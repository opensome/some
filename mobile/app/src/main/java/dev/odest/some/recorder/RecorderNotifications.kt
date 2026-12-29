package dev.odest.some.recorder

import android.annotation.SuppressLint
import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.text.format.DateUtils
import androidx.annotation.StringRes
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import dev.odest.some.AppEntry
import dev.odest.some.R
import dev.odest.some.download.Downloads
import dev.odest.some.intent
import dev.odest.some.ui.components.isGranted

/** The notifications of the [Recorder]: the one with its buttons while it records, and how that ended. */
internal class RecorderNotifications(private val context: Context) {

    private val manager = NotificationManagerCompat.from(context)

    private fun canShow() =
        Downloads.notificationPermission.let { it == null || context.isGranted(it) } && manager.areNotificationsEnabled()

    /** The one [RecorderService] stays with. */
    fun stage(stage: RecorderStage): Notification {
        val progress = (stage as? RecorderStage.Recording)?.progress
        val title = when {
            progress == null && stage is RecorderStage.Saving -> R.string.recorder_saving
            progress == null -> R.string.recorder_title
            progress.isPaused -> R.string.recorder_is_paused
            else -> R.string.recorder_is_recording
        }
        return builder(title).run {
            setOngoing(true)
            setOnlyAlertOnce(true)
            setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            setShowWhen(false)
            // In words short enough for all three to fit.
            if (progress != null) {
                if (progress.isPaused) {
                    setContentText(DateUtils.formatElapsedTime(progress.millis / 1_000))
                    addButton(R.drawable.ic_widget_play, R.string.downloader_resume, RecorderService.ACTION_RESUME)
                } else {
                    // Android counts on by itself.
                    setWhen(System.currentTimeMillis() - progress.millisNow())
                    setShowWhen(true)
                    setUsesChronometer(true)
                    addButton(R.drawable.ic_widget_pause, R.string.player_pause, RecorderService.ACTION_PAUSE)
                }
                addButton(R.drawable.ic_recorder, R.string.stop, RecorderService.ACTION_STOP)
                when (progress.microphone) {
                    true -> addButton(R.drawable.ic_recorder, R.string.recorder_microphone_off, RecorderService.ACTION_MICROPHONE_OFF)
                    false -> addButton(R.drawable.ic_recorder, R.string.recorder_microphone_on, RecorderService.ACTION_MICROPHONE_ON)
                    null -> Unit
                }
            }
            build()
        }
    }

    // canShow() checks the permission.
    @SuppressLint("MissingPermission")
    fun showStage(stage: RecorderStage) {
        if (stage != RecorderStage.Idle && canShow()) manager.notify(STAGE_ID, stage(stage))
    }

    @SuppressLint("MissingPermission")
    fun showNews(news: RecorderNews) {
        if (canShow()) manager.notify(NEWS_ID, builder(news.text).setAutoCancel(true).build())
    }

    /** Takes away how the last recording ended. */
    fun forgetNews() = manager.cancel(NEWS_ID)

    private fun NotificationCompat.Builder.addButton(icon: Int, @StringRes label: Int, action: String) {
        val press = PendingIntent.getService(context, 0, RecorderService.intent(context, action), PendingIntent.FLAG_IMMUTABLE)
        addAction(icon, context.getString(label), press)
    }

    private fun builder(@StringRes title: Int): NotificationCompat.Builder {
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL_ID, NotificationManagerCompat.IMPORTANCE_LOW)
                .setName(context.getString(R.string.recorder_title))
                .build(),
        )
        val open = PendingIntent.getActivity(
            context, 0, AppEntry.RECORDER.intent(context), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_recorder)
            .setContentTitle(context.getString(title))
            .setSilent(true)
            .setContentIntent(open)
    }

    companion object {
        const val STAGE_ID = 5_331_702
        private const val NEWS_ID = 5_331_703
        private const val CHANNEL_ID = "recorder"
    }
}
