package app.peeper.mobile.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.CameraSource
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.SourceFilter
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.TileState
import app.peeper.mobile.core.model.icon
import app.peeper.mobile.core.model.label
import app.peeper.mobile.core.model.tone
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.icons.vector
import app.peeper.mobile.ui.theme.Hearth
import kotlinx.coroutines.delay

/** A camera picture's width over its height, wherever the app lays one out. */
internal const val PICTURE_RATIO = 16f / 9f

/** Corner radius of a camera tile; the live picture is rounded to match. */
val TileRadius = 12.dp

@Composable
fun StateDot(color: Color, modifier: Modifier = Modifier) {
    Box(modifier.size(8.dp).background(color, CircleShape))
}

/** Dot, icon and word together: the state is never carried by colour alone. */
@Composable
fun StateLabel(state: TileState, catalog: StringCatalog, modifier: Modifier = Modifier) {
    val color = Hearth.colors.tone(state.tone())
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        StateDot(color)
        Icon(state.icon().vector(), contentDescription = null, tint = color, modifier = Modifier.size(14.dp))
        Text(state.label(catalog), color = color, style = MaterialTheme.typography.labelMedium)
    }
}

/** A 16:9 tile. [video] draws the live picture over the placeholder when the screen provides one. */
@Composable
fun CameraTile(
    camera: CameraUi,
    catalog: StringCatalog,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    video: @Composable BoxScope.() -> Unit = {},
) {
    val colors = Hearth.colors
    val shape = RoundedCornerShape(TileRadius)
    val description = stringResource(R.string.camera_tile_desc, camera.name, camera.state.label(catalog))
    Column(
        modifier
            .clip(shape)
            .background(colors.surface)
            .border(1.dp, colors.line, shape)
            .clickable(onClick = onClick)
            .semantics(mergeDescendants = true) { contentDescription = description },
    ) {
        Box(Modifier.fillMaxWidth().aspectRatio(PICTURE_RATIO).background(colors.surface3)) {
            Icon(
                camera.state.icon().vector(),
                contentDescription = null,
                tint = colors.text3,
                modifier = Modifier.align(Alignment.Center).size(28.dp),
            )
            video()
        }
        Column(Modifier.padding(horizontal = 10.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                camera.name,
                color = colors.text,
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            StateLabel(camera.state, catalog)
        }
    }
}

@Composable
fun PeeperChip(label: String, selected: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = Hearth.colors
    FilterChip(
        selected = selected,
        onClick = onClick,
        modifier = modifier,
        label = { Text(label) },
        // The check mark says "selected" without relying on the fill colour.
        leadingIcon = if (selected) {
            { Icon(PeeperIcons.Check, contentDescription = null, modifier = Modifier.size(FilterChipDefaults.IconSize)) }
        } else {
            null
        },
        shape = RoundedCornerShape(10.dp),
        border = FilterChipDefaults.filterChipBorder(
            enabled = true,
            selected = selected,
            borderColor = colors.line,
            selectedBorderColor = colors.accent,
        ),
        colors = FilterChipDefaults.filterChipColors(
            containerColor = colors.surface,
            labelColor = colors.text2,
            selectedContainerColor = colors.surface3,
            selectedLabelColor = colors.text,
            selectedLeadingIconColor = colors.accentText,
        ),
    )
}

/** A row of chips that scrolls sideways when it does not fit. */
@Composable
fun <T> ChipRow(
    entries: List<T>,
    selected: (T) -> Boolean,
    label: @Composable (T) -> String,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
) {
    LazyRow(
        modifier,
        contentPadding = PaddingValues(horizontal = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(entries) { item -> PeeperChip(label(item), selected(item), { onSelect(item) }) }
    }
}

@Composable
fun CameraSource.label(): String = stringResource(
    when (this) {
        CameraSource.LAN -> R.string.source_lan
        CameraSource.EZVIZ -> R.string.source_ezviz
        CameraSource.IMOU -> R.string.source_imou
    },
)

@Composable
fun SourceFilter.label(): String = source?.label() ?: stringResource(R.string.source_all)

/** Unix seconds that advance every half minute, so "5 minutes ago" keeps up while the screen is open. */
@Composable
fun nowSeconds(): State<Long> = produceState(System.currentTimeMillis() / 1000) {
    while (true) {
        delay(30_000)
        value = System.currentTimeMillis() / 1000
    }
}

/** The thin border used by cards that are not tiles. */
@Composable
fun hairline(): BorderStroke = BorderStroke(1.dp, Hearth.colors.line)
