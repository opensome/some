package dev.odest.some.download

import android.content.Context
import android.text.format.Formatter
import androidx.annotation.StringRes
import dev.odest.some.R
import dev.odest.some.core.LinkDownload
import dev.odest.some.core.LinkFailure
import dev.odest.some.core.LinkStage
import dev.odest.some.player.formatTime

/** How far [download] is, or what it waits for, or why there is nothing of it. */
internal fun statusText(context: Context, download: LinkDownload): String {
    fun size(bytes: Long) = Formatter.formatShortFileSize(context, bytes)
    // A size that is only guessed would go up and down.
    val soFar = if (download.guessed) {
        val percent = download.progress?.let { context.getString(R.string.percent, (it * 100).toInt()) }
        listOfNotNull(size(download.got), percent).joinToString(" · ")
    } else {
        listOfNotNull(download.got, download.size).joinToString(" / ", transform = ::size)
    }
    return when (val stage = download.stage) {
        LinkStage.Looking -> context.getString(R.string.downloader_looking)
        LinkStage.Choosing -> context.getString(R.string.downloader_choosing)
        LinkStage.Waiting -> context.getString(R.string.transfer_queued)
        LinkStage.Running -> listOfNotNull(
            soFar,
            download.secondsLeft?.let { context.getString(R.string.transfer_left, formatTime(it * 1000)) },
        ).joinToString(" · ")
        LinkStage.Reconnecting -> context.getString(R.string.downloader_reconnecting)
        LinkStage.Joining -> context.getString(R.string.downloader_joining)
        LinkStage.Paused -> listOfNotNull(
            context.getString(R.string.downloader_paused),
            soFar.takeIf { download.got > 0 },
        ).joinToString(" · ")
        is LinkStage.Failed -> context.getString(stage.failure.reason)
        is LinkStage.Done -> context.getString(R.string.download_notification_done)
    }
}

@get:StringRes
private val LinkFailure.reason: Int
    get() = when (this) {
        LinkFailure.PAGE -> R.string.downloader_error_page
        LinkFailure.PROTECTED -> R.string.downloader_error_protected
        LinkFailure.LIVE -> R.string.downloader_error_live
        LinkFailure.UNSUPPORTED -> R.string.downloader_error_unsupported
        LinkFailure.REFUSED -> R.string.downloader_error_refused
        LinkFailure.UNREACHABLE -> R.string.downloader_error_unreachable
        LinkFailure.UNREADABLE -> R.string.downloader_error_unreadable
        LinkFailure.FULL -> R.string.storage_full
        LinkFailure.UNWRITABLE -> R.string.downloader_error_unwritable
    }

/** Whether it could go better another time. */
internal val LinkFailure.canPass: Boolean
    get() = this != LinkFailure.PAGE && this != LinkFailure.PROTECTED && this != LinkFailure.UNSUPPORTED
