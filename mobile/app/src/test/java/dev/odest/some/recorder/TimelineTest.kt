package dev.odest.some.recorder

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TimelineTest {

    private fun loud(samples: Int) = FloatArray(samples * EARS) { 0.5f }

    /** What the left ear hears in [range]. */
    private fun SoundTrack.heard(range: LongRange): List<Float> {
        val mix = FloatArray(range.count() * EARS)
        mixInto(range, mix)
        return mix.filterIndexed { index, _ -> index % EARS == 0 }
    }

    @Test
    fun pausesAreLeftOut() {
        val time = Timeline()
        assertFalse(time.hasBegun)
        assertEquals(0L, time.length(50))
        assertNull(time.next(0, 50))
        time.run(100)
        time.pause(300)
        time.run(1000)
        assertTrue(time.isRunning)
        assertEquals(200L, time.length(900))
        assertEquals(300L, time.length(1100))
        assertEquals(100L until 250L, time.next(0, 250))
        assertEquals(250L until 300L, time.next(150, 2000))
        assertNull("It hasn't gone on yet", time.next(200, 900))
        assertEquals(1000L until 1100L, time.next(200, 1100))
        assertNull(time.next(300, 1100))
    }

    @Test
    fun whatWasNotHeardIsSilent() {
        val track = SoundTrack()
        track.put(-2, loud(4))
        assertEquals(listOf(0.5f, 0.5f, 0f, 0f), track.heard(0L..3))
        // Long after the last one, so it is where it says.
        track.put(10_000, loud(2))
        track.put(20_000, loud(1))
        assertEquals(listOf(0f, 0.5f, 0.5f, 0f), track.heard(9_999L..10_002))
        assertEquals(listOf(0f, 0.5f), track.heard(19_999L..20_000))
    }

    @Test
    fun packetsThatAreALittleOffJoin() {
        val track = SoundTrack()
        track.put(0, loud(480))
        track.put(500, loud(480))
        track.put(940, loud(480))
        assertTrue(track.heard(0L..1439).all { it == 0.5f })
        assertEquals(listOf(0f), track.heard(1440L..1440))
    }

    @Test
    fun whatComesTooLateIsLost() {
        val track = SoundTrack()
        assertEquals(List(4) { 0f }, track.heard(0L..3))
        track.put(2, loud(4))
        assertEquals(listOf(0.5f, 0.5f, 0f), track.heard(4L..6))
    }

    @Test
    fun twoSourcesAddUp() {
        val mix = FloatArray(3 * EARS)
        SoundTrack().apply { put(0, loud(2)) }.mixInto(0L..2, mix)
        SoundTrack().apply { put(1, loud(2)) }.mixInto(0L..2, mix)
        assertArrayEquals(floatArrayOf(0.5f, 0.5f, 1f, 1f, 0.5f, 0.5f), mix, 0f)
    }

    @Test
    fun aLongRecordingTakesNoMoreRoom() {
        val track = SoundTrack()
        var at = 0L
        repeat(1_000) {
            track.put(at, loud(960))
            if (it % 5 == 4) assertTrue(track.heard(at - 4 * 960 until at + 960).all { sample -> sample == 0.5f })
            at += 960
        }
    }

    @Test
    fun timesAreExact() {
        assertEquals(48_000L, samplesIn(1_000_000))
        assertEquals(1_000_000L, microsOf(48_000))
        // Ten hours
        assertEquals(36_000_000_000, microsOf(samplesIn(36_000_000_000)))
    }
}
