package dev.odest.some.recorder

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Handler
import java.nio.ByteOrder
import kotlin.math.roundToInt

private const val TYPE = MediaFormat.MIMETYPE_AUDIO_AAC
private const val BITS = 192_000

/** Encodes sound that is given to it in blocks of [BLOCK] samples. */
internal class SoundEncoder private constructor(private val codec: MediaCodec) {

    /** The buffers it waits with. */
    private val free = ArrayDeque<Int>()

    val isReady get() = free.isNotEmpty()

    /** Takes the first [size] samples of [mix], which belong at the sample number [at] of the file. */
    fun put(mix: FloatArray, size: Int, at: Long) {
        val index = free.removeFirst()
        val buffer = codec.getInputBuffer(index)!!.order(ByteOrder.nativeOrder()).asShortBuffer()
        for (it in 0 until size * EARS) buffer.put((mix[it] * Short.MAX_VALUE).roundToInt().coerceIn(-32_768, 32_767).toShort())
        codec.queueInputBuffer(index, 0, size * EARS * Short.SIZE_BYTES, microsOf(at), 0)
    }

    /** Says that nothing follows. */
    fun end(at: Long) = codec.queueInputBuffer(free.removeFirst(), 0, 0, microsOf(at), MediaCodec.BUFFER_FLAG_END_OF_STREAM)

    fun release() = codec.release()

    companion object {
        /** As many as AAC has together. */
        const val BLOCK = 1_024

        /** @param callback Gets what it makes, on the thread of [handler]. */
        fun open(callback: MediaCodec.Callback, handler: Handler): SoundEncoder {
            val codec = MediaCodec.createEncoderByType(TYPE)
            val encoder = SoundEncoder(codec)
            try {
                codec.setCallback(
                    object : MediaCodec.Callback() {
                        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) = encoder.free.addLast(index)
                        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) =
                            callback.onOutputBufferAvailable(codec, index, info)
                        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) = callback.onOutputFormatChanged(codec, format)
                        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) = callback.onError(codec, e)
                    },
                    handler,
                )
                val format = MediaFormat.createAudioFormat(TYPE, RATE, EARS).apply {
                    setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                    setInteger(MediaFormat.KEY_BIT_RATE, BITS)
                    setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, BLOCK * EARS * Short.SIZE_BYTES)
                }
                codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                codec.start()
            } catch (e: IllegalStateException) {
                codec.release()
                throw e
            }
            return encoder
        }
    }
}
