package app.peeper.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.core.model.GridBody
import app.peeper.mobile.core.model.LoadState
import app.peeper.mobile.core.model.gridBody
import app.peeper.mobile.core.model.SourceFilter
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.effectiveFilter
import app.peeper.mobile.core.model.filteredBy
import app.peeper.mobile.core.model.sourceChips
import app.peeper.mobile.ui.FakeData
import app.peeper.mobile.ui.components.CameraTile
import app.peeper.mobile.ui.components.ChipRow
import app.peeper.mobile.ui.components.EmptyState
import app.peeper.mobile.ui.components.ErrorNote
import app.peeper.mobile.ui.components.ScreenHeader
import app.peeper.mobile.ui.components.label
import app.peeper.mobile.ui.components.messageRes
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.rememberCatalog
import app.peeper.mobile.ui.theme.PeeperTheme

/**
 * The camera tab: title, add button, source chips and a grid of 16:9 tiles that gets more
 * columns on wider screens. [tileVideo] draws live video over a tile's placeholder; the grid
 * only composes visible tiles, so only those tiles ever ask for a stream.
 *
 * [load] tells a first load from a really empty list and carries the last refresh failure:
 * with no cameras the failure replaces the grid, with cameras it shows as a banner over them.
 * Pulling down or tapping Try again calls [onRefresh].
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CameraGridScreen(
    cameras: List<CameraUi>,
    catalog: StringCatalog,
    selected: SourceFilter,
    onSelect: (SourceFilter) -> Unit,
    onOpen: (CameraUi) -> Unit,
    onAdd: () -> Unit,
    modifier: Modifier = Modifier,
    load: LoadState = LoadState(loaded = true),
    onRefresh: () -> Unit = {},
    tileVideo: @Composable BoxScope.(CameraUi) -> Unit = {},
) {
    val chips = remember(cameras) { sourceChips(cameras) }
    val filter = effectiveFilter(selected, chips)
    val shown = remember(cameras, filter) { cameras.filteredBy(filter) }

    Column(modifier.fillMaxSize()) {
        ScreenHeader(
            title = stringResource(R.string.cameras_title),
            actions = {
                IconButton(onClick = onAdd) {
                    Icon(PeeperIcons.Plus, contentDescription = stringResource(R.string.action_add_camera))
                }
            },
        )
        PullToRefreshBox(
            isRefreshing = load.refreshing && load.loaded,
            onRefresh = onRefresh,
            modifier = Modifier.fillMaxSize(),
        ) {
            when (gridBody(load, cameras.size)) {
                GridBody.LOADING -> LoadingCameras()
                GridBody.FAILED -> ScrollableState {
                    EmptyState(
                        title = stringResource(R.string.cameras_load_failed),
                        body = load.error?.let { stringResource(it.messageRes()) },
                        action = { Button(onClick = onRefresh) { Text(stringResource(R.string.action_retry)) } },
                    )
                }
                GridBody.EMPTY -> ScrollableState {
                    EmptyState(
                        title = stringResource(R.string.cameras_empty_title),
                        body = stringResource(R.string.cameras_empty_body),
                        action = { Button(onClick = onAdd) { Text(stringResource(R.string.action_add_camera)) } },
                    )
                }
                GridBody.CAMERAS -> Column {
                    load.error?.let { RefreshBanner(it, onRefresh) }
                    ChipRow(
                        entries = chips,
                        selected = { it.filter == filter },
                        label = { chip -> stringResource(R.string.chip_with_count, chip.filter.label(), chip.count) },
                        onSelect = { onSelect(it.filter) },
                    )
                    LazyVerticalGrid(
                        columns = GridCells.Adaptive(minSize = TILE_MIN_WIDTH),
                        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 16.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        items(shown, key = { it.id }) { camera ->
                            CameraTile(camera, catalog, onClick = { onOpen(camera) }) { this.tileVideo(camera) }
                        }
                    }
                }
            }
        }
    }
}

/** Two columns on a phone held upright, three or more in landscape and on tablets. */
private val TILE_MIN_WIDTH = 160.dp

@Composable
private fun LoadingCameras() {
    val label = stringResource(R.string.cameras_loading)
    Box(Modifier.fillMaxSize().semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        CircularProgressIndicator()
    }
}

/** Pull-to-refresh needs something scrollable under it, even when the tab only shows a message. */
@Composable
private fun ScrollableState(content: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), contentAlignment = Alignment.TopCenter) {
        content()
    }
}

/** The last refresh failed but older cameras are still listed. */
@Composable
private fun RefreshBanner(kind: FailureKind, onRetry: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ErrorNote(kind, Modifier.weight(1f))
        TextButton(onClick = onRetry) { Text(stringResource(R.string.action_retry)) }
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 720)
@Composable
private fun CameraGridPreview() {
    PeeperTheme(dark = false) {
        CameraGridScreen(FakeData.cameras, rememberCatalog(), SourceFilter.ALL, {}, {}, {})
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 720)
@Composable
private fun CameraGridDarkPreview() {
    PeeperTheme(dark = true) {
        CameraGridScreen(FakeData.cameras, rememberCatalog(), SourceFilter.LAN, {}, {}, {})
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 480)
@Composable
private fun CameraGridEmptyPreview() {
    PeeperTheme(dark = false) {
        CameraGridScreen(emptyList(), rememberCatalog(), SourceFilter.ALL, {}, {}, {})
    }
}

@Preview(showBackground = true, widthDp = 720, heightDp = 360)
@Composable
private fun CameraGridLandscapePreview() {
    PeeperTheme(dark = true) {
        CameraGridScreen(
            FakeData.cameras, rememberCatalog(), SourceFilter.ALL, {}, {}, {},
            load = LoadState(loaded = true, error = FailureKind.UNREACHABLE),
        )
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 480)
@Composable
private fun CameraGridFailedPreview() {
    PeeperTheme(dark = false) {
        CameraGridScreen(
            emptyList(), rememberCatalog(), SourceFilter.ALL, {}, {}, {},
            load = LoadState(loaded = true, error = FailureKind.UNREACHABLE),
        )
    }
}
