package dev.odest.some.recorder

// When what was seen and heard belongs into the file. Everything is counted in samples of sound since
// the recording began, so that the pictures and the sound can't drift apart, however long it is.

/** How many samples a second has. */
internal const val RATE = 48_000

/** A sample is for the left ear and the right one. */
internal const val EARS = 2

/**
 * How far a packet can be from where the last one ended and still go on from there. The clocks of the sound
 * aren't exact, and a gap for each packet would be heard as a crackle.
 */
private const val NEAR = RATE / 20

/** How many samples of sound [micros] take. */
internal fun samplesIn(micros: Long): Long = micros * (RATE / 1_000) / 1_000

/** How many microseconds [samples] take. */
internal fun microsOf(samples: Long): Long = samples * 1_000 / (RATE / 1_000)

/** The parts of the time since it began that are in the file: all but the pauses. */
internal class Timeline {

    /** [end] is null while it goes on. */
    private class Part(val start: Long, var end: Long? = null)

    private val parts = mutableListOf<Part>()

    val isRunning get() = parts.lastOrNull()?.let { it.end == null } == true
    val hasBegun get() = parts.isNotEmpty()

    /** Goes on at [now], or begins. */
    fun run(now: Long) {
        if (!isRunning) parts += Part(now)
    }

    fun pause(now: Long) {
        if (isRunning) parts.last().run { end = maxOf(now, start) }
    }

    /** How long the file is at [now]. */
    fun length(now: Long): Long = parts.sumOf { (minOf(it.end ?: now, now) - it.start).coerceAtLeast(0) }

    /**
     * What comes into the file after the first [written] samples of it, as far as it is before [until] and
     * without a pause in it, or null if there is nothing yet.
     */
    fun next(written: Long, until: Long): LongRange? {
        var left = written
        for (part in parts) {
            val end = part.end
            if (end == null || left < end - part.start) {
                return (part.start + left until minOf(end ?: until, until)).takeUnless { it.isEmpty() }
            }
            left -= end - part.start
        }
        return null
    }
}

/** The sound of one source, until it is mixed. */
internal class SoundTrack {

    /** Where the first of the samples that are kept belongs. */
    private var start = 0L

    /** How many of them there are, from [head] on. */
    private var count = 0
    private var head = 0
    private var kept = FloatArray(RATE * EARS)

    private val end get() = start + count

    /** Adds the first [size] samples of [packet], which was heard from [at] on. Between packets there is silence. */
    fun put(at: Long, packet: FloatArray, size: Int = packet.size / EARS) {
        val goesOn = count > 0 && at - end in -NEAR..NEAR
        // What is too late, or from before it began.
        val late = if (goesOn) 0 else (end - at).coerceIn(0, size.toLong()).toInt()
        if (late == size) return
        val gap = if (goesOn) 0 else at + late - end
        if (count == 0) {
            start += gap
            append(packet, late, size - late)
        } else {
            append(null, 0, gap.toInt())
            append(packet, late, size - late)
        }
    }

    /** Adds [size] samples of [packet] after its first [from], or silence. */
    private fun append(packet: FloatArray?, from: Int, size: Int) {
        val needed = (count + size) * EARS
        if (head * EARS + needed > kept.size) {
            val room = if (needed > kept.size) FloatArray(maxOf(needed, kept.size * 2)) else kept
            kept.copyInto(room, 0, head * EARS, (head + count) * EARS)
            kept = room
            head = 0
        }
        val to = (head + count) * EARS
        if (packet == null) kept.fill(0f, to, to + size * EARS) else packet.copyInto(kept, to, from * EARS, (from + size) * EARS)
        count += size
    }

    /** Adds what belongs at [range] to [mix], and forgets all until its end. */
    fun mixInto(range: LongRange, mix: FloatArray) {
        forget(range.first)
        val until = minOf(end, range.last + 1)
        for (at in start until until) {
            val from = (head + (at - start).toInt()) * EARS
            val to = (at - range.first).toInt() * EARS
            for (ear in 0 until EARS) mix[to + ear] += kept[from + ear]
        }
        forget(range.last + 1)
    }

    /** Lets go of all that is before [until], such as in a pause. */
    fun forget(until: Long) {
        if (until <= start) return
        val gone = minOf(until - start, count.toLong()).toInt()
        head += gone
        count -= gone
        start = until
    }
}
