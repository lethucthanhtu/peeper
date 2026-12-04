package app.peeper.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.AccountUi
import app.peeper.mobile.ui.FakeData
import app.peeper.mobile.ui.components.ScreenHeader
import app.peeper.mobile.ui.components.hairline
import app.peeper.mobile.ui.components.label
import app.peeper.mobile.ui.theme.Hearth
import app.peeper.mobile.ui.theme.PeeperTheme

/** Settings tab: signed-in cloud accounts, version information and open-source licences. */
@Composable
fun SettingsScreen(
    accounts: List<AccountUi>,
    appVersion: String,
    engineVersion: String,
    onRemove: (AccountUi) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = Hearth.colors
    var pendingRemoval by remember { mutableStateOf<AccountUi?>(null) }

    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        ScreenHeader(title = stringResource(R.string.settings_title))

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
            Text(
                stringResource(R.string.settings_licences_body),
                color = colors.text2,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }

    pendingRemoval?.let { account ->
        AlertDialog(
            onDismissRequest = { pendingRemoval = null },
            title = { Text(stringResource(R.string.settings_remove_title)) },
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
                    stringResource(R.string.settings_account_row, account.brand.label(), account.cameras),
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
        SettingsScreen(FakeData.accounts, "0.1.0", "0.3.0", onRemove = {})
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 720)
@Composable
private fun SettingsDarkEmptyPreview() {
    PeeperTheme(dark = true) {
        SettingsScreen(emptyList(), "0.1.0", "0.3.0", onRemove = {})
    }
}
