package dev.odest.some.ui.home

import android.util.Log
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.odest.some.R
import dev.odest.some.ui.components.EdgePadding
import dev.odest.some.ui.components.HeaderHeight
import dev.odest.some.ui.components.IconButtonEdgeInset
import dev.odest.some.ui.components.ItemGap
import dev.odest.some.ui.components.LoadMoreFooter
import dev.odest.some.ui.components.VideoCard
import dev.odest.some.ui.components.VideoCardMinWidth
import dev.odest.some.ui.components.rememberGridTitleLines
import dev.odest.some.ui.music.TrackMenu
import dev.odest.some.youtube.MusicCollection
import dev.odest.some.youtube.MusicTrack
import dev.odest.some.youtube.MusicVideo
import dev.odest.some.youtube.MusicWhole
import dev.odest.some.youtube.YouTubeMusic
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private const val TAG = "ArtistShelf"

/** The albums or videos of an artist, a page at a time. */
internal class ArtistShelfViewModel : ViewModel() {
    var collections by mutableStateOf(emptyList<MusicCollection>())
        private set
    var videos by mutableStateOf(emptyList<MusicVideo>())
        private set
    var loading by mutableStateOf(false)
        private set
    var failed by mutableStateOf(false)
        private set

    /** Whether nothing follows what is there. */
    var complete by mutableStateOf(false)
        private set
    private var next: String? = null

    /** Loads the first page of [whole], or the one that follows, unless one is loading already. */
    fun loadMore(whole: MusicWhole) {
        if (loading || complete) return
        loading = true
        failed = false
        viewModelScope.launch {
            try {
                val page = YouTubeMusic.whole(whole, next)
                collections = (collections + page.collections).distinctBy { it.playlistId }
                videos = (videos + page.videos).distinctBy { it.track.videoId }
                next = page.next
                complete = next == null
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Log.w(TAG, "Could not load ${whole.key}", e)
                failed = true
            } finally {
                loading = false
            }
        }
    }
}

/**
 * All albums or videos of the shelf called [title] on an artist's page, as YouTube Music has them
 * behind the shelf's arrow: covers or video cards, as many columns as fit.
 *
 * @param isOnTop Whether this page is the one showing, which takes the back gesture.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun ArtistShelfScreen(
    title: String,
    whole: MusicWhole,
    bottomPadding: Dp,
    isOnTop: Boolean,
    onBack: () -> Unit,
    onOpenVideo: (MusicTrack) -> Unit,
    onOpenCollection: (MusicCollection) -> Unit,
) {
    val model: ArtistShelfViewModel = viewModel(key = "artist-shelf-${whole.key}")
    LaunchedEffect(whole) { if (model.collections.isEmpty() && model.videos.isEmpty()) model.loadMore(whole) }
    BackHandler(enabled = isOnTop, onBack = onBack)
    var menuTrack by remember { mutableStateOf<MusicTrack?>(null) }
    val gridState = rememberLazyGridState()
    val titleLines = rememberGridTitleLines(gridState)
    val count = model.collections.size + model.videos.size

    Surface(Modifier.fillMaxSize(), color = Color.Transparent, contentColor = MaterialTheme.colorScheme.onSurface) {
        LazyVerticalGrid(
            columns = GridCells.Adaptive(if (model.videos.isEmpty()) CollectionGridMinWidth else VideoCardMinWidth),
            state = gridState,
            contentPadding = PaddingValues(start = EdgePadding, end = EdgePadding, top = EdgePadding, bottom = EdgePadding + bottomPadding),
            horizontalArrangement = Arrangement.spacedBy(ItemGap),
            verticalArrangement = Arrangement.spacedBy(ItemGap),
            modifier = Modifier.fillMaxSize(),
        ) {
            item(key = "header", span = { GridItemSpan(maxLineSpan) }) {
                Row(
                    Modifier.fullBleed(EdgePadding).height(HeaderHeight).padding(start = IconButtonEdgeInset, end = EdgePadding),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = onBack, shapes = IconButtonDefaults.shapes()) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back))
                    }
                    Spacer(Modifier.width(ItemGap))
                    Text(
                        "${whole.artist.name} · $title",
                        style = MaterialTheme.typography.titleLarge,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            items(model.collections, key = { it.playlistId }) { collection ->
                CollectionGridItem(
                    thumbnailUrl = collection.thumbnailUrl,
                    title = collection.title,
                    subtitle = collection.subtitle,
                    menu = MenuCollection.Music(collection),
                    onClick = { onOpenCollection(collection) },
                )
            }
            items(model.videos, key = { it.track.videoId }) { video ->
                VideoCard(
                    title = video.track.title,
                    channelName = null,
                    channelAvatarUrl = null,
                    thumbnail = video.track.thumbnailUrl,
                    isLive = false,
                    durationSeconds = video.track.durationSeconds,
                    details = video.subtitle.orEmpty(),
                    downloadKeys = emptyList(),
                    onClick = { onOpenVideo(video.track) },
                    onLongClick = { menuTrack = video.track },
                    titleMinLines = titleLines,
                )
            }
            if (!model.complete) {
                item(key = "footer", span = { GridItemSpan(maxLineSpan) }) {
                    LaunchedEffect(count) { if (count > 0) model.loadMore(whole) }
                    LoadMoreFooter(failed = model.failed, onRetry = { model.loadMore(whole) })
                }
            }
        }
        menuTrack?.let { TrackMenu(it, onDismiss = { menuTrack = null }) }
    }
}
