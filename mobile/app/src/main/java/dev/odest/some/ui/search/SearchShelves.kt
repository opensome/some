package dev.odest.some.ui.search

import dev.odest.some.youtube.SearchItem

/**
 * How many Shorts a search has to find at once for them to stand in a shelf of their own. Fewer
 * would leave it empty, so they stay cards between the others.
 */
private const val SHORTS_SHELF = 5

/**
 * The results [before] with those just [found] after them, each once. Enough Shorts go to a shelf
 * where the first of them is. There is only one, which the later ones go to; what was there before
 * it stays as it is, for nothing should move that somebody is looking at.
 */
internal fun addResults(before: List<SearchItem>, found: List<SearchItem>): List<SearchItem> {
    val shelf = before.firstNotNullOfOrNull { item -> (item as? SearchItem.Shelf)?.takeIf { it.of == SearchItem.Shelf.Of.Shorts } }
    val known = (before + shelf?.items.orEmpty()).mapTo(HashSet()) { it.url }
    val new = found.filter { known.add(it.url) }
    val shorts = new.filter { it.isShort }
    return when {
        shelf != null -> before.map { if (it === shelf) shelf.copy(items = shelf.items + shorts) else it } + (new - shorts.toSet())
        shorts.size < SHORTS_SHELF -> before + new
        else -> before + new.mapNotNull { item ->
            when {
                item === shorts.first() -> SearchItem.Shelf(SearchItem.Shelf.Of.Shorts, shorts)
                item.isShort -> null
                else -> item
            }
        }
    }
}

/**
 * The results with each shelf under a full row of a grid with [columns], or there would be a hole
 * above it, since it takes a row of its own.
 */
internal fun underFullRows(items: List<SearchItem>, columns: Int): List<SearchItem> = buildList {
    val waiting = mutableListOf<SearchItem>()
    var inRow = 0
    for (item in items) {
        if (item is SearchItem.Shelf) {
            waiting += item
            continue
        }
        if (inRow == 0) {
            addAll(waiting)
            waiting.clear()
        }
        add(item)
        inRow = (inRow + 1) % columns
    }
    addAll(waiting)
}

private val SearchItem.isShort: Boolean get() = this is SearchItem.Video && video.isShort
