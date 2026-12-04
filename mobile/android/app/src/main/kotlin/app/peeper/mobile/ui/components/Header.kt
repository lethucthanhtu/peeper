package app.peeper.mobile.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.theme.Hearth

/** Screen title row. [navigation] sits before the title (a back button), [actions] after it. */
@Composable
fun ScreenHeader(
    title: String,
    modifier: Modifier = Modifier,
    navigation: (@Composable () -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        navigation?.invoke()
        Text(
            title,
            color = Hearth.colors.text,
            style = MaterialTheme.typography.headlineSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).semantics { heading() },
        )
        actions()
    }
}

@Composable
fun BackButton(onClick: () -> Unit) {
    IconButton(onClick) {
        Icon(PeeperIcons.ArrowBack, contentDescription = stringResource(R.string.action_back))
    }
}

/** The user-facing sentence for a failure class. */
fun FailureKind.messageRes(): Int = when (this) {
    FailureKind.INVALID_INPUT -> R.string.error_invalid_input
    FailureKind.NOT_FOUND -> R.string.error_not_found
    FailureKind.AUTH -> R.string.error_auth
    FailureKind.UNREACHABLE -> R.string.error_unreachable
    FailureKind.UNSUPPORTED -> R.string.error_unsupported
    FailureKind.INTERNAL -> R.string.error_internal
}

/** An error line with an icon, announced by screen readers when it appears. */
@Composable
fun ErrorNote(kind: FailureKind, modifier: Modifier = Modifier) {
    val colors = Hearth.colors
    Row(
        modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(PeeperIcons.Warning, contentDescription = null, tint = colors.bad, modifier = Modifier.size(18.dp))
        Text(stringResource(kind.messageRes()), color = colors.bad, style = MaterialTheme.typography.bodyMedium)
    }
}

/** Title and body for a tab with nothing to show, with an optional action under them. */
@Composable
fun EmptyState(
    title: String,
    body: String?,
    modifier: Modifier = Modifier,
    action: (@Composable () -> Unit)? = null,
) {
    Column(
        modifier.fillMaxWidth().padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
    ) {
        Icon(PeeperIcons.Camera, contentDescription = null, tint = Hearth.colors.text3, modifier = Modifier.size(40.dp))
        Text(title, color = Hearth.colors.text, style = MaterialTheme.typography.titleMedium)
        if (body != null) {
            Text(body, color = Hearth.colors.text2, style = MaterialTheme.typography.bodyMedium)
        }
        action?.invoke()
    }
}
