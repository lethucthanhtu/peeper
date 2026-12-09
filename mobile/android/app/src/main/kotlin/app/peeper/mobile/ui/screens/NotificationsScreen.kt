package app.peeper.mobile.ui.screens

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.NotificationFilter
import app.peeper.mobile.core.model.NotificationUi
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.filteredBy
import app.peeper.mobile.core.model.labelKey
import app.peeper.mobile.core.model.notificationChips
import app.peeper.mobile.core.model.unreadCount
import app.peeper.mobile.core.time.relativeTime
import app.peeper.mobile.ui.FakeData
import app.peeper.mobile.ui.components.ChipRow
import app.peeper.mobile.ui.components.EmptyState
import app.peeper.mobile.ui.components.PICTURE_RATIO
import app.peeper.mobile.ui.components.ScreenHeader
import app.peeper.mobile.ui.components.hairline
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.rememberCatalog
import app.peeper.mobile.ui.theme.Hearth
import app.peeper.mobile.ui.theme.PeeperTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The notification tab: filter chips, a card per event and a mark-all-read action.
 * [picture] returns the stored JPEG for a notification, or null when it has none. Tapping a
 * card opens its camera through [onOpen]. A line under the header says alerts only arrive
 * while the app is open (owner decision D7: no push alerts).
 */
@Composable
fun NotificationsScreen(
    items: List<NotificationUi>,
    catalog: StringCatalog,
    nowSec: Long,
    selected: NotificationFilter,
    onSelect: (NotificationFilter) -> Unit,
    onMarkAllRead: () -> Unit,
    picture: (String) -> ByteArray?,
    modifier: Modifier = Modifier,
    onOpen: (NotificationUi) -> Unit = {},
) {
    val chips = remember(items) { notificationChips(items) }
    val shown = remember(items, selected) { items.filteredBy(selected) }
    val unread = remember(items) { items.unreadCount() }

    Column(modifier.fillMaxSize()) {
        ScreenHeader(
            title = stringResource(R.string.notifications_title),
            actions = {
                TextButton(onClick = onMarkAllRead, enabled = unread > 0) {
                    Text(stringResource(R.string.notifications_mark_read))
                }
            },
        )
        Text(
            stringResource(R.string.notifications_foreground_only),
            color = Hearth.colors.text3,
            style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp),
        )
        if (items.isEmpty()) {
            EmptyState(title = stringResource(R.string.notifications_empty), body = null)
            return@Column
        }
        ChipRow(
            entries = chips,
            selected = { it.filter == selected },
            label = { chip -> stringResource(R.string.chip_with_count, chip.filter.label(), chip.count) },
            onSelect = { onSelect(it.filter) },
        )
        LazyColumn(
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            items(shown, key = { it.id }) { item ->
                NotificationCard(item, catalog, nowSec, picture, onOpen = { onOpen(item) })
            }
        }
    }
}

@Composable
private fun NotificationFilter.label(): String = stringResource(
    when (this) {
        NotificationFilter.ALL -> R.string.notif_filter_all
        NotificationFilter.PERSON -> R.string.notif_filter_person
        NotificationFilter.MOTION -> R.string.notif_filter_motion
        NotificationFilter.OTHER -> R.string.notif_filter_other
    },
)

@Composable
private fun NotificationCard(
    item: NotificationUi,
    catalog: StringCatalog,
    nowSec: Long,
    picture: (String) -> ByteArray?,
    onOpen: () -> Unit,
) {
    val colors = Hearth.colors
    val kind = catalog.get(item.kind.labelKey())
    val time = relativeTime(nowSec, item.at, catalog)
    val unreadWord = stringResource(R.string.notif_unread_desc)
    val spoken = stringResource(R.string.notif_item_desc, kind, item.cameraName, time) +
        if (item.read) "" else ", $unreadWord"

    val openLabel = stringResource(R.string.notif_open_camera)
    Card(
        onClick = onOpen,
        modifier = Modifier.fillMaxWidth().clearAndSetSemantics {
            contentDescription = spoken
            role = Role.Button
            onClick(label = openLabel) {
                onOpen()
                true
            }
        },
        shape = RoundedCornerShape(12.dp),
        colors = CardDefaults.cardColors(containerColor = colors.surface),
        border = hairline(),
    ) {
        Row(Modifier.padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            if (item.hasPicture) {
                Thumbnail(item.id, picture, Modifier.width(96.dp))
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    kind,
                    color = colors.text,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    item.cameraName,
                    color = colors.text2,
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(time, color = colors.text3, style = MaterialTheme.typography.bodySmall)
            }
            if (!item.read) {
                // Dot plus word, so unread never depends on colour alone.
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(Modifier.size(8.dp).clip(RoundedCornerShape(4.dp)).background(colors.accent))
                    Text(unreadWord, color = colors.accentText, style = MaterialTheme.typography.labelSmall)
                }
            }
        }
    }
}

/** Decodes the picture off the main thread; shows a neutral box until it is ready or when it fails. */
@Composable
private fun Thumbnail(id: String, picture: (String) -> ByteArray?, modifier: Modifier = Modifier) {
    var bitmap by remember(id) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(id) {
        bitmap = withContext(Dispatchers.Default) {
            picture(id)?.let { bytes ->
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            }
        }
    }
    val shape = RoundedCornerShape(8.dp)
    Box(modifier.aspectRatio(PICTURE_RATIO).clip(shape).background(Hearth.colors.surface3), contentAlignment = Alignment.Center) {
        val shown = bitmap
        if (shown != null) {
            Image(shown, contentDescription = stringResource(R.string.notif_picture_desc), contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        } else {
            Icon(PeeperIcons.Camera, contentDescription = null, tint = Hearth.colors.text3, modifier = Modifier.size(20.dp))
        }
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 640)
@Composable
private fun NotificationsPreview() {
    PeeperTheme(dark = false) {
        NotificationsScreen(FakeData.notifications, rememberCatalog(), FakeData.NOW, NotificationFilter.ALL, {}, {}, { null })
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 640)
@Composable
private fun NotificationsDarkPreview() {
    PeeperTheme(dark = true) {
        NotificationsScreen(FakeData.notifications, rememberCatalog(), FakeData.NOW, NotificationFilter.PERSON, {}, {}, { null })
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 360)
@Composable
private fun NotificationsEmptyPreview() {
    PeeperTheme(dark = false) {
        NotificationsScreen(emptyList(), rememberCatalog(), FakeData.NOW, NotificationFilter.ALL, {}, {}, { null })
    }
}
