package app.peeper.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.AccountUi
import app.peeper.mobile.core.model.SharperZoomMode
import app.peeper.mobile.core.video.DecoderChoice
import app.peeper.mobile.core.video.DecoderMode
import app.peeper.mobile.core.video.FallbackReason
import app.peeper.mobile.ui.FakeData
import app.peeper.mobile.ui.describe
import app.peeper.mobile.ui.components.PeeperChip
import app.peeper.mobile.ui.components.ScreenHeader
import app.peeper.mobile.ui.components.hairline
import app.peeper.mobile.ui.components.label
import app.peeper.mobile.ui.theme.Hearth
import app.peeper.mobile.ui.theme.PeeperTheme

/**
 * Settings tab: the video decoder choice, the Sharper zoom choice, signed-in cloud accounts,
 * how alerts arrive, language and appearance, version information and open-source licences.
 * [decoderNow] is what plays right now and [decoderLast] what played last. [sharpAvailable] is
 * false below Android 13, where nothing sharpens and the zoom chip never shows; the Sharper zoom
 * section then says so. [onLanguage] opens the system's per-app language page (Android 13 and
 * newer); without it the section only says the app follows the phone's language.
 */
@Composable
fun SettingsScreen(
    accounts: List<AccountUi>,
    appVersion: String,
    engineVersion: String,
    onRemove: (AccountUi) -> Unit,
    modifier: Modifier = Modifier,
    decoderMode: DecoderMode = DecoderMode.AUTO,
    decoderNow: DecoderChoice? = null,
    decoderLast: DecoderChoice? = null,
    onDecoderMode: (DecoderMode) -> Unit = {},
    sharperZoom: SharperZoomMode = SharperZoomMode.AUTO,
    onSharperZoomChange: (SharperZoomMode) -> Unit = {},
    sharpAvailable: Boolean = true,
    onLanguage: (() -> Unit)? = null,
) {
    val colors = Hearth.colors
    var pendingRemoval by remember { mutableStateOf<AccountUi?>(null) }

    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        ScreenHeader(title = stringResource(R.string.settings_title))

        Section(stringResource(R.string.settings_decoding)) {
            DecoderSection(decoderMode, decoderNow, decoderLast, onDecoderMode)
        }

        Section(stringResource(R.string.settings_sharper_zoom)) {
            Text(
                stringResource(R.string.settings_sharper_zoom_body),
                color = colors.text2,
                style = MaterialTheme.typography.bodyMedium,
            )
            if (!sharpAvailable) {
                Text(
                    stringResource(R.string.settings_sharper_zoom_unavailable),
                    color = colors.text2,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            Column(Modifier.selectableGroup()) {
                ModeOption(stringResource(R.string.settings_sharper_zoom_auto), sharperZoom == SharperZoomMode.AUTO) {
                    onSharperZoomChange(SharperZoomMode.AUTO)
                }
                ModeOption(stringResource(R.string.settings_sharper_zoom_off), sharperZoom == SharperZoomMode.OFF) {
                    onSharperZoomChange(SharperZoomMode.OFF)
                }
            }
        }

        Section(stringResource(R.string.settings_accounts)) {
            if (accounts.isEmpty()) {
                Text(
                    stringResource(R.string.settings_accounts_empty),
                    color = colors.text2,
                    style = MaterialTheme.typography.bodyMedium,
                )
            } else {
                accounts.forEach { account ->
                    AccountRow(account, onRemove = { pendingRemoval = account })
                }
            }
        }

        // No push: owner decision D7. Say so where people look for notification settings.
        Section(stringResource(R.string.settings_alerts)) {
            Note(stringResource(R.string.notifications_foreground_only))
        }

        Section(stringResource(R.string.settings_language)) {
            Note(stringResource(R.string.settings_language_body))
            Note(stringResource(R.string.settings_theme_body))
            onLanguage?.let { open ->
                TextButton(onClick = open, modifier = Modifier.heightIn(min = 48.dp)) {
                    Text(stringResource(R.string.settings_language_action))
                }
            }
        }

        Section(stringResource(R.string.settings_about)) {
            Text(
                stringResource(R.string.settings_version, appVersion),
                color = colors.text,
                style = MaterialTheme.typography.bodyMedium,
            )
            if (engineVersion.isNotEmpty()) {
                Text(
                    stringResource(R.string.settings_engine_version, engineVersion),
                    color = colors.text2,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }

        Section(stringResource(R.string.settings_licences)) {
            stringResource(R.string.settings_licences_body).lines().filter { it.isNotBlank() }.forEach { Note(it) }
        }
    }

    pendingRemoval?.let { account ->
        AlertDialog(
            onDismissRequest = { pendingRemoval = null },
            title = { Text(stringResource(R.string.settings_remove_title, account.label)) },
            text = { Text(stringResource(R.string.settings_remove_body)) },
            confirmButton = {
                TextButton(onClick = {
                    pendingRemoval = null
                    onRemove(account)
                }) { Text(stringResource(R.string.action_remove)) }
            },
            dismissButton = {
                TextButton(onClick = { pendingRemoval = null }) { Text(stringResource(R.string.action_cancel)) }
            },
        )
    }
}

@Composable
private fun DecoderSection(
    mode: DecoderMode,
    now: DecoderChoice?,
    last: DecoderChoice?,
    onMode: (DecoderMode) -> Unit,
) {
    val colors = Hearth.colors
    Text(
        stringResource(R.string.decoder_hint),
        color = colors.text2,
        style = MaterialTheme.typography.bodyMedium,
    )
    val group = stringResource(R.string.settings_decoding)
    Row(
        modifier = Modifier.selectableGroup().semantics { contentDescription = group },
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        DecoderMode.entries.forEach { option ->
            val label = stringResource(option.labelRes())
            val description = stringResource(R.string.decoder_option_desc, label, stringResource(option.descriptionRes()))
            val chosen = option == mode
            PeeperChip(
                label = label,
                selected = chosen,
                onClick = { onMode(option) },
                // One of three, so a radio button rather than the chip's own checkbox role. This
                // modifier is outside the chip's, so its role wins.
                modifier = Modifier.semantics {
                    contentDescription = description
                    role = Role.RadioButton
                    selected = chosen
                },
            )
        }
    }

    // What decodes right now. The Settings tab has no picture of its own, so when nothing plays
    // it names the decoder the last picture used. A warning colour only for a forced mode that
    // had to fall back; an Auto fallback is plain information.
    val shown = now ?: last
    val text = when {
        now != null -> stringResource(R.string.decoder_now, now.describe())
        last != null -> stringResource(R.string.decoder_last, last.describe())
        else -> stringResource(R.string.decoder_none)
    }
    val spoken = when {
        now != null -> stringResource(R.string.decoder_now, now.describe(spoken = true))
        last != null -> stringResource(R.string.decoder_last, last.describe(spoken = true))
        else -> text
    }
    Text(
        text,
        color = if (shown?.warn == true && shown.fallback != null) colors.warn else colors.text2,
        style = MaterialTheme.typography.bodyMedium,
        modifier = Modifier.semantics {
            contentDescription = spoken
            liveRegion = LiveRegionMode.Polite
        },
    )
}

private fun DecoderMode.labelRes(): Int = when (this) {
    DecoderMode.AUTO -> R.string.decoder_auto
    DecoderMode.HARDWARE -> R.string.decoder_hardware
    DecoderMode.SOFTWARE -> R.string.decoder_software
}

private fun DecoderMode.descriptionRes(): Int = when (this) {
    DecoderMode.AUTO -> R.string.decoder_auto_desc
    DecoderMode.HARDWARE -> R.string.decoder_hardware_desc
    DecoderMode.SOFTWARE -> R.string.decoder_software_desc
}

@Composable
private fun Section(title: String, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            title,
            color = Hearth.colors.text,
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.semantics { heading() },
        )
        content()
    }
}

/** A line of secondary body text. */
@Composable
private fun Note(text: String) {
    Text(text, color = Hearth.colors.text2, style = MaterialTheme.typography.bodyMedium)
}

/** One radio row; the whole row is the 48 dp touch target and announces as a radio button. */
@Composable
private fun ModeOption(label: String, selected: Boolean, onSelect: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .selectable(selected = selected, onClick = onSelect, role = Role.RadioButton),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected = selected, onClick = null)
        Text(
            label,
            color = Hearth.colors.text,
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.padding(start = 12.dp),
        )
    }
}

@Composable
private fun AccountRow(account: AccountUi, onRemove: () -> Unit) {
    val colors = Hearth.colors
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
        colors = CardDefaults.cardColors(containerColor = colors.surface),
        border = hairline(),
    ) {
        Row(Modifier.padding(start = 16.dp, top = 8.dp, bottom = 8.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(account.label, color = colors.text, style = MaterialTheme.typography.titleSmall)
                Text(
                    pluralStringResource(R.plurals.settings_account_row, account.cameras, account.brand.label(), account.cameras),
                    color = colors.text2,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            TextButton(onClick = onRemove) {
                Text(stringResource(R.string.settings_remove_account), color = colors.bad)
            }
        }
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 720)
@Composable
private fun SettingsPreview() {
    PeeperTheme(dark = false) {
        SettingsScreen(
            FakeData.accounts,
            "0.1.0",
            "0.3.0",
            onRemove = {},
            decoderMode = DecoderMode.HARDWARE,
            decoderNow = DecoderChoice("c2.qti.avc.decoder", hardware = true, fallback = null, warn = false),
        )
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 720)
@Composable
private fun SettingsDarkEmptyPreview() {
    PeeperTheme(dark = true) {
        SettingsScreen(
            emptyList(),
            "0.1.0",
            "0.3.0",
            onRemove = {},
            decoderMode = DecoderMode.HARDWARE,
            decoderLast = DecoderChoice(
                "c2.android.avc.decoder",
                hardware = false,
                fallback = FallbackReason.NO_HARDWARE,
                warn = true,
            ),
        )
    }
}
