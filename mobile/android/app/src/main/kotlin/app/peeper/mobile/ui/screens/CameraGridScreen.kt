package app.peeper.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.SourceFilter
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.effectiveFilter
import app.peeper.mobile.core.model.filteredBy
import app.peeper.mobile.core.model.sourceChips
import app.peeper.mobile.ui.FakeData
import app.peeper.mobile.ui.components.CameraTile
import app.peeper.mobile.ui.components.ChipRow
import app.peeper.mobile.ui.components.EmptyState
import app.peeper.mobile.ui.components.ScreenHeader
import app.peeper.mobile.ui.components.label
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.rememberCatalog
import app.peeper.mobile.ui.theme.PeeperTheme

/**
 * The camera tab: title, add button, source chips and a two-column grid of 16:9 tiles.
 * [tileVideo] draws live video over a tile's placeholder; the grid only composes visible tiles,
 * so only those tiles ever ask for a stream.
 */
@Composable
fun CameraGridScreen(
    cameras: List<CameraUi>,
    catalog: StringCatalog,
    selected: SourceFilter,
    onSelect: (SourceFilter) -> Unit,
    onOpen: (CameraUi) -> Unit,
    onAdd: () -> Unit,
    modifier: Modifier = Modifier,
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
        if (cameras.isEmpty()) {
            EmptyState(
                title = stringResource(R.string.cameras_empty_title),
                body = stringResource(R.string.cameras_empty_body),
                action = { Button(onClick = onAdd) { Text(stringResource(R.string.action_add_camera)) } },
            )
        } else {
            ChipRow(
                entries = chips,
                selected = { it.filter == filter },
                label = { chip -> stringResource(R.string.chip_with_count, chip.filter.label(), chip.count) },
                onSelect = { onSelect(it.filter) },
            )
            LazyVerticalGrid(
                columns = GridCells.Fixed(2),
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
