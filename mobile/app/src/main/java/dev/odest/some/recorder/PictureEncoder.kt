package dev.odest.some.recorder

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecInfo.CodecCapabilities
import android.media.MediaCodecInfo.CodecProfileLevel
import android.media.MediaCodecInfo.EncoderCapabilities
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.util.Log
import android.util.Size
import android.view.Surface
import androidx.core.os.bundleOf
import java.io.IOException
import kotlin.math.roundToInt

private const val TAG = "Recorder"

/** H.264 plays everywhere, and every phone has an encoder for it. */
private const val TYPE = MediaFormat.MIMETYPE_VIDEO_AVC

/** How often a picture is whole. A video can only be cut at those. */
private const val SECONDS_BETWEEN_WHOLE_PICTURES = 2

/** A screen that stands still is shown again after this long, which makes the last picture clear. */
private const val REPEAT_AFTER_MICROS = 100_000L

/** How large the pictures of the video are, and how many a second has at most. */
internal data class Shape(val width: Int, val height: Int, val rate: Int) {

    /** How many bits a second takes. Pictures that stay as they are need far fewer. */
    val bits: Int get() = (width.toDouble() * height * rate * 0.1).coerceIn(2e6, 60e6).toInt()

    companion object {
        /** For a screen of [size], with no side longer than [longest], and sides the encoder can do. */
        fun fitting(size: Size, longest: Int, rate: Int, widthStep: Int = 2, heightStep: Int = 2): Shape {
            val scale = (longest.toDouble() / maxOf(size.width, size.height)).coerceAtMost(1.0)
            fun side(side: Int, step: Int) = ((side * scale / step).roundToInt() * step).coerceIn(step, longest / step * step)
            return Shape(side(size.width, widthStep), side(size.height, heightStep), rate)
        }
    }
}

/** Makes a video of what is drawn on its [surface]. */
internal class PictureEncoder private constructor(val codec: MediaCodec, val surface: Surface, val shape: Shape) {

    /** While it is [suspended], it lets go of what is drawn. */
    fun suspend(suspended: Boolean) = codec.setParameters(bundleOf(MediaCodec.PARAMETER_KEY_SUSPEND to if (suspended) 1 else 0))

    fun release() {
        codec.release()
        surface.release()
    }

    /** An encoder of the device with the shape to try it with. */
    private class Way(val encoder: MediaCodecInfo, val shape: Shape, val isPromised: Boolean)

    companion object {
        /** What is tried in turn: the longest side, and how many pictures a second has. */
        private val HardwareLimits = listOf(Int.MAX_VALUE to 60, Int.MAX_VALUE to 30, 1920 to 60, 1920 to 30, 1280 to 30)

        /** The processor also has to do whatever is recorded. */
        private val SoftwareLimits = listOf(1920 to 30, 1280 to 30)

        /**
         * Opens the best encoder that the device has for a screen of [size]: one in hardware before one on the processor,
         * and as large and smooth as it can. What an encoder says of itself isn't always so, so each has to
         * start, and if none does that says it can, the others are tried, too.
         *
         * @param callback Gets what it makes, on the thread of [handler].
         * @throws IOException if there is no way.
         */
        fun open(size: Size, callback: MediaCodec.Callback, handler: Handler): PictureEncoder {
            val ways = ways(size)
            for (way in ways.filter { it.isPromised } + ways.filterNot { it.isPromised }) {
                val encoder = highLevel(way.encoder)?.let { start(way, it, callback, handler) }
                    ?: start(way, null, callback, handler)
                    ?: continue
                Log.i(TAG, "Recording ${size.width}x${size.height} as ${way.shape} with ${way.encoder.name}")
                return encoder
            }
            throw IOException("No encoder for a video of $size")
        }

        private fun ways(size: Size): List<Way> {
            val encoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { info ->
                info.isEncoder && info.supportedTypes.any { it.equals(TYPE, ignoreCase = true) } &&
                    CodecCapabilities.COLOR_FormatSurface in info.getCapabilitiesForType(TYPE).colorFormats
            }
            val (hardware, software) = encoders.partition { it.isHardware }
            fun of(encoders: List<MediaCodecInfo>, limits: List<Pair<Int, Int>>) = limits.flatMap { (longest, rate) ->
                encoders.map { encoder ->
                    val sizes = encoder.getCapabilitiesForType(TYPE).videoCapabilities!!
                    val shape = Shape.fitting(size, longest, rate, sizes.widthAlignment, sizes.heightAlignment)
                    Way(encoder, shape, sizes.areSizeAndRateSupported(shape.width, shape.height, rate.toDouble()))
                }
            }
            return (of(hardware, HardwareLimits) + of(software, SoftwareLimits)).distinctBy { it.encoder.name to it.shape }
        }

        private val MediaCodecInfo.isHardware: Boolean
            get() = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) isHardwareAccelerated
            else !name.startsWith("OMX.google.") && !name.startsWith("c2.android.")

        /** The highest level of the profile that looks best for its bits, or null if [encoder] doesn't have that. */
        private fun highLevel(encoder: MediaCodecInfo): Int? = encoder.getCapabilitiesForType(TYPE).profileLevels
            .filter { it.profile == CodecProfileLevel.AVCProfileHigh }
            .maxOfOrNull { it.level }

        /** The encoder at work, or null if it can't. With a [highLevel] it has the high profile, or else its own choice. */
        private fun start(way: Way, highLevel: Int?, callback: MediaCodec.Callback, handler: Handler): PictureEncoder? {
            val codec = try {
                MediaCodec.createByCodecName(way.encoder.name)
            } catch (e: IOException) {
                Log.w(TAG, "${way.encoder.name} can't be opened", e)
                return null
            }
            var surface: Surface? = null
            try {
                codec.setCallback(callback, handler)
                codec.configure(format(way, highLevel), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                surface = codec.createInputSurface()
                codec.start()
                return PictureEncoder(codec, surface, way.shape)
            } catch (e: IllegalStateException) {
                // Also what a codec throws of its own
                Log.w(TAG, "${way.encoder.name} can't do ${way.shape}", e)
            } catch (e: IllegalArgumentException) {
                Log.w(TAG, "${way.encoder.name} doesn't know ${way.shape}", e)
            }
            codec.release()
            surface?.release()
            return null
        }

        private fun format(way: Way, highLevel: Int?): MediaFormat {
            val shape = way.shape
            val able = way.encoder.getCapabilitiesForType(TYPE).encoderCapabilities!!
            return MediaFormat.createVideoFormat(TYPE, shape.width, shape.height).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, CodecCapabilities.COLOR_FormatSurface)
                setInteger(MediaFormat.KEY_BIT_RATE, shape.bits)
                if (able.isBitrateModeSupported(EncoderCapabilities.BITRATE_MODE_VBR)) {
                    setInteger(MediaFormat.KEY_BITRATE_MODE, EncoderCapabilities.BITRATE_MODE_VBR)
                }
                setInteger(MediaFormat.KEY_FRAME_RATE, shape.rate)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, SECONDS_BETWEEN_WHOLE_PICTURES)
                setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, REPEAT_AFTER_MICROS)
                if (highLevel != null) {
                    setInteger(MediaFormat.KEY_PROFILE, CodecProfileLevel.AVCProfileHigh)
                    setInteger(MediaFormat.KEY_LEVEL, highLevel)
                }
                // It has to keep up with the screen.
                setInteger(MediaFormat.KEY_PRIORITY, 0)
                setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709)
                setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED)
                setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    // Many screens draw more pictures than that.
                    setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, shape.rate.toFloat())
                    setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
                } else {
                    // Which also has it make no pictures that need later ones.
                    setInteger(MediaFormat.KEY_LATENCY, 1)
                }
            }
        }
    }
}
