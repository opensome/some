package dev.odest.some.download

import android.annotation.SuppressLint
import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import dev.odest.some.AppEntry
import dev.odest.some.R
import dev.odest.some.core.LinkDownload
import dev.odest.some.core.LinkStage
import dev.odest.some.intent
import dev.odest.some.ui.components.isGranted
import kotlin.math.roundToInt

/** The notifications of the [LinkDownloads]: how far they are while they last, and how each of them ended. */
internal class LinkNotifications(private val context: Context) {

    private val manager = NotificationManagerCompat.from(context)

    private fun canShow() =
        Downloads.notificationPermission.let { it == null || context.isGranted(it) } && manager.areNotificationsEnabled()

    /** The one [LinkDownloadService] stays with, about the [downloads] that go on. */
    fun progress(downloads: List<LinkDownload>): Notification {
        val only = downloads.singleOrNull()
        val size = downloads.sumOf { it.size ?: 0 }
        val isKnown = size > 0 && downloads.all { it.size != null }
        val percent = if (isKnown) (downloads.sumOf { it.got } * 100f / size).roundToInt().coerceAtMost(100) else null
        val pause = PendingIntent.getService(context, 0, LinkDownloadService.pauseIntent(context), PendingIntent.FLAG_IMMUTABLE)
        return builder(android.R.drawable.stat_sys_download, only?.name ?: context.getString(R.string.downloader_title))
            .setContentText(only?.let { statusText(context, it) })
            .setProgress(100, percent ?: 0, percent == null)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .addAction(android.R.drawable.ic_media_pause, context.getString(R.string.player_pause), pause)
            .build()
    }

    // canShow() checks the permission.
    @SuppressLint("MissingPermission")
    fun showProgress(downloads: List<LinkDownload>) {
        if (canShow()) manager.notify(PROGRESS_ID, progress(downloads))
    }

    /** Says how [download] ended, while its page isn't in sight. */
    @SuppressLint("MissingPermission")
    fun showEnded(download: LinkDownload) {
        if (!canShow()) return
        val icon = if (download.stage is LinkStage.Done) android.R.drawable.stat_sys_download_done else android.R.drawable.stat_notify_error
        val notification = builder(icon, download.name)
            .setContentText(statusText(context, download))
            .setAutoCancel(true)
            .build()
        manager.notify("link:${download.id}".hashCode(), notification)
    }

    private fun builder(icon: Int, title: String): NotificationCompat.Builder {
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL_ID, NotificationManagerCompat.IMPORTANCE_LOW)
                .setName(context.getString(R.string.downloader_title))
                .build(),
        )
        val open = PendingIntent.getActivity(
            context, 0, AppEntry.DOWNLOADER.intent(context), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(icon)
            .setContentTitle(title)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setSilent(true)
            .setContentIntent(open)
    }

    companion object {
        const val PROGRESS_ID = 5_331_701
        private const val CHANNEL_ID = "links"
    }
}
