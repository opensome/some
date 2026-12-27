package dev.odest.some.ui.search

import dev.odest.some.youtube.SearchItem
import dev.odest.some.youtube.YouTubeVideo
import org.junit.Assert.assertEquals
import org.junit.Test

class SearchShelvesTest {

    /** Videos by their numbers, Shorts with a minus. */
    private fun found(vararg ids: Int): List<SearchItem> = ids.map { id ->
        SearchItem.Video(
            YouTubeVideo("$id", "", null, null, null, isLive = false, durationSeconds = null, viewCount = null, isShort = id < 0),
        )
    }

    private fun shelf(vararg ids: Int) = SearchItem.Shelf(SearchItem.Shelf.Of.Shorts, found(*ids))

    @Test
    fun manyShortsGoToOneShelf() {
        // Four aren't enough, and stay where they are for good.
        val first = addResults(emptyList(), found(1, -1, -2, 2, -3, -4))
        assertEquals(found(1, -1, -2, 2, -3, -4), first)

        val second = addResults(first, found(3, -5, 4, -6, -7, -8, 5, -9))
        assertEquals(first + found(3) + shelf(-5, -6, -7, -8, -9) + found(4, 5), second)

        // The next ones join them, each once.
        val third = addResults(second, found(-9, -10, 5, 6))
        assertEquals(first + found(3) + shelf(-5, -6, -7, -8, -9, -10) + found(4, 5, 6), third)
    }

    @Test
    fun aShelfComesUnderAFullRow() {
        val items = found(1, 2) + shelf(-1) + found(3, 4)
        assertEquals(items, underFullRows(items, 1))
        assertEquals(items, underFullRows(items, 2))
        assertEquals(found(1, 2, 3) + shelf(-1) + found(4), underFullRows(items, 3))
        // Nothing fills the row any more.
        assertEquals(found(1, 2, 3, 4) + shelf(-1), underFullRows(items, 5))
        // The first can lead.
        assertEquals(listOf(shelf(-1)) + found(1, 2), underFullRows(listOf(shelf(-1)) + found(1, 2), 2))
    }
}
