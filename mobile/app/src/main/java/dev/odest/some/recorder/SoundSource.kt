package dev.odest.some.recorder

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.AudioTimestamp
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.projection.MediaProjection
import android.os.Build
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.annotation.RequiresPermission

private const val TAG = "Recorder"

/** Something that is heard, and what of it isn't in the video yet. */
internal class SoundSource private constructor(private val record: AudioRecord, private val echo: AcousticEchoCanceler?) {

    val track = SoundTrack()
    private val ears = record.channelCount
    private val packet = ShortArray(PACKET * ears)
    private val samples = FloatArray(PACKET * EARS)
    private val stamp = AudioTimestamp()

    /** How many samples were read of it. */
    private var read = 0L
    private var isBroken = false

    /**
     * Takes what has been heard since the last time, without waiting for more.
     *
     * @param origin The moment, as [System.nanoTime] says it, that the track counts from, in microseconds.
     */
    fun listen(origin: Long) {
        while (!isBroken) {
            val size = record.read(packet, 0, packet.size, AudioRecord.READ_NON_BLOCKING)
            if (size < 0) {
                Log.w(TAG, "A source of sound went away ($size)")
                isBroken = true
            }
            if (size <= 0) return
            val count = size / ears
            for (at in 0 until count) for (ear in 0 until EARS) {
                samples[at * EARS + ear] = packet[at * ears + ear % ears] / 32_768f
            }
            track.put(samplesIn(heardAt(read, count) - origin), samples, count)
            read += count
        }
    }

    /** When the sample number [first] was heard, in microseconds. There are [count] from there on. */
    private fun heardAt(first: Long, count: Int): Long =
        if (record.getTimestamp(stamp, AudioTimestamp.TIMEBASE_MONOTONIC) == AudioRecord.SUCCESS) {
            stamp.nanoTime / 1_000 + microsOf(first - stamp.framePosition)
        } else {
            System.nanoTime() / 1_000 - microsOf(count.toLong())
        }

    fun release() {
        echo?.release()
        record.release()
    }

    companion object {
        /** A fiftieth of a second */
        private const val PACKET = RATE / 50

        /** Room for a second of sound, so a busy moment doesn't lose any. */
        private const val BUFFER = RATE

        /** What the apps play that let others record them, or null if it can't be heard. */
        @RequiresApi(Build.VERSION_CODES.Q)
        @RequiresPermission(Manifest.permission.RECORD_AUDIO)
        fun ofDevice(projection: MediaProjection): SoundSource? {
            val apps = AudioPlaybackCaptureConfiguration.Builder(projection)
                .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                .addMatchingUsage(AudioAttributes.USAGE_GAME)
                .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                .build()
            return start(AudioFormat.CHANNEL_IN_STEREO) { setAudioPlaybackCaptureConfig(apps) }
        }

        /**
         * The voice of the user, or null if it can't be heard.
         *
         * @param withDevice Whether what the device plays is recorded, too, and shouldn't be heard twice.
         */
        @RequiresPermission(Manifest.permission.RECORD_AUDIO)
        fun ofMicrophone(context: Context, withDevice: Boolean): SoundSource? = start(AudioFormat.CHANNEL_IN_MONO, withDevice) {
            setAudioSource(MediaRecorder.AudioSource.MIC)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) setContext(context)
        }

        // Both callers have asked for it.
        @SuppressLint("MissingPermission")
        private fun start(channels: Int, withoutEcho: Boolean = false, about: AudioRecord.Builder.() -> Unit): SoundSource? {
            val format = AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(RATE)
                .setChannelMask(channels)
                .build()
            val record = try {
                AudioRecord.Builder()
                    .apply(about)
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(BUFFER * format.channelCount * Short.SIZE_BYTES)
                    .build()
            } catch (e: UnsupportedOperationException) {
                Log.w(TAG, "A source of sound can't be opened", e)
                return null
            }
            record.startRecording()
            if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                Log.w(TAG, "A source of sound doesn't start")
                record.release()
                return null
            }
            val echo = if (withoutEcho && AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(record.audioSessionId) else null
            echo?.enabled = true
            return SoundSource(record, echo)
        }
    }
}
