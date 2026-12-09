package app.peeper.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.NotOnMobile
import app.peeper.mobile.ui.components.hairline
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.theme.Hearth

/**
 * A quiet card naming the desktop features this camera has that the phone app does not, so
 * nobody searches for them (UX-18, owner decision D12).
 */
@Composable
internal fun NotOnMobileCard(missing: List<NotOnMobile>, modifier: Modifier = Modifier) {
    if (missing.isEmpty()) return
    val colors = Hearth.colors
    OutlinedCard(modifier.fillMaxWidth(), border = hairline()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Icon(PeeperIcons.Info, contentDescription = null, tint = colors.text2, modifier = Modifier.size(18.dp))
                Text(
                    stringResource(R.string.not_on_mobile_title),
                    color = colors.text,
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.semantics { heading() },
                )
            }
            missing.forEach { feature ->
                Text("• " + stringResource(feature.labelRes()), color = colors.text2, style = MaterialTheme.typography.bodyMedium)
            }
            Text(stringResource(R.string.not_on_mobile_body), color = colors.text3, style = MaterialTheme.typography.bodySmall)
        }
    }
}

private fun NotOnMobile.labelRes(): Int = when (this) {
    NotOnMobile.PLAYBACK -> R.string.not_on_mobile_playback
    NotOnMobile.PRESETS -> R.string.not_on_mobile_presets
    NotOnMobile.TALK -> R.string.not_on_mobile_talk
}
