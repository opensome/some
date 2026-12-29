package dev.odest.some.recorder

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.ParcelFileDescriptor
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.util.MediaFormatUtil
import androidx.media3.common.util.UnstableApi
import androidx.media3.muxer.BufferInfo
import androidx.media3.muxer.Mp4Muxer
import androidx.media3.muxer.MuxerException
import androidx.media3.muxer.SeekableMuxerOutput
import java.io.IOException
import java.nio.ByteBuffer

/**
 * An ordinary MP4 that is being written. All the time it can be played as far as it says it goes, so what there
 * is stays when the app is ended.
 *
 * All of it throws an [IOException] when it can't be written.
 */
@OptIn(UnstableApi::class)
internal class VideoFile(out: ParcelFileDescriptor) {

    private val muxer = Mp4Muxer.Builder(SeekableMuxerOutput.of(ParcelFileDescriptor.AutoCloseOutputStream(out.dup())))
        // Pictures and sound take turns by the second rather than each time, which makes its index small.
        .setSampleBatchingEnabled(true)
        .setSampleCopyingEnabled(true)
        .build()

    /** One of its tracks, which begins once the encoder says what it makes. */
    inner class Track {
        private var id: Int? = null
        private var last = -1L

        /** Whether anything is in it. */
        val hasBegun get() = last >= 0

        fun begin(format: MediaFormat) {
            id = writing { muxer.addTrack(MediaFormatUtil.createFormatFromMediaFormat(format)) }
        }

        /** Adds what an encoder made, which belongs [at] this microsecond. */
        fun put(buffer: ByteBuffer, info: MediaCodec.BufferInfo, at: Long) {
            // Two can't be at the same moment, as when the last one before a pause came late.
            last = maxOf(at, last + 1)
            val flags = if (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0) C.BUFFER_FLAG_KEY_FRAME else 0
            val id = id ?: return
            writing { muxer.writeSampleData(id, buffer, BufferInfo(last, info.size, flags)) }
        }

        /** Lets the last of it last until [at]. */
        fun end(at: Long) {
            val nothing = BufferInfo(maxOf(at, last + 1), 0, C.BUFFER_FLAG_END_OF_STREAM)
            val id = id ?: return
            if (hasBegun) writing { muxer.writeSampleData(id, ByteBuffer.allocateDirect(0), nothing) }
        }
    }

    fun close() = writing { muxer.close() }

    private fun <T> writing(write: () -> T): T = try {
        write()
    } catch (e: MuxerException) {
        throw IOException(e)
    }
}
