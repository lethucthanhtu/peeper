package app.peeper.mobile.ui.screens

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.CameraSource
import app.peeper.mobile.core.model.DiscoveredUi
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.core.model.FieldError
import app.peeper.mobile.core.model.LanField
import app.peeper.mobile.core.model.LanForm
import app.peeper.mobile.core.model.SignInOutcome
import app.peeper.mobile.core.model.validateLanForm
import app.peeper.mobile.engine.EngineFailure
import app.peeper.mobile.ui.components.BackButton
import app.peeper.mobile.ui.components.ChipRow
import app.peeper.mobile.ui.components.ErrorNote
import app.peeper.mobile.ui.components.ScreenHeader
import app.peeper.mobile.ui.theme.Hearth
import app.peeper.mobile.ui.theme.PeeperTheme
import kotlinx.coroutines.launch

private enum class AddMode { LAN, EZVIZ, IMOU }

private fun Throwable.failureKind(): FailureKind = (this as? EngineFailure)?.kind ?: FailureKind.INTERNAL

/**
 * Add a camera: a LAN form with discovery, or an EZVIZ or Imou cloud sign-in with an optional
 * verification-code step. Passwords and codes live in plain `remember` state only, never in
 * saved instance state. [onDone] receives the number of cameras a cloud sign-in added, or null.
 */
@Composable
fun AddCameraScreen(
    onBack: () -> Unit,
    onAddLan: suspend (LanForm) -> Result<Unit>,
    onDiscover: suspend () -> Result<List<DiscoveredUi>>,
    onSignIn: suspend (CameraSource, String, String, String) -> Result<SignInOutcome>,
    onSubmitCode: suspend (String, String) -> Result<SignInOutcome>,
    onDone: (camerasAdded: Int?) -> Unit,
    modifier: Modifier = Modifier,
) {
    var mode by rememberSaveable { mutableStateOf(AddMode.LAN) }
    Column(modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState())) {
        ScreenHeader(title = stringResource(R.string.add_title), navigation = { BackButton(onBack) })
        ChipRow(
            entries = AddMode.entries,
            selected = { it == mode },
            label = {
                stringResource(
                    when (it) {
                        AddMode.LAN -> R.string.add_mode_lan
                        AddMode.EZVIZ -> R.string.add_mode_ezviz
                        AddMode.IMOU -> R.string.add_mode_imou
                    },
                )
            },
            onSelect = { mode = it },
        )
        // Keyed so that switching tabs discards whatever was typed, including secrets.
        key(mode) {
            when (mode) {
                AddMode.LAN -> LanSection(onAddLan, onDiscover, onDone)
                AddMode.EZVIZ -> CloudSection(CameraSource.EZVIZ, onSignIn, onSubmitCode, onDone)
                AddMode.IMOU -> CloudSection(CameraSource.IMOU, onSignIn, onSubmitCode, onDone)
            }
        }
    }
}

@Composable
private fun LanSection(
    onAddLan: suspend (LanForm) -> Result<Unit>,
    onDiscover: suspend () -> Result<List<DiscoveredUi>>,
    onDone: (Int?) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var form by remember { mutableStateOf(LanForm()) }
    var submitted by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<FailureKind?>(null) }
    var discovering by remember { mutableStateOf(false) }
    var found by remember { mutableStateOf<List<DiscoveredUi>?>(null) }
    var discoverFailure by remember { mutableStateOf<FailureKind?>(null) }

    // Errors only appear after the first attempt, so an empty form is not shouted at.
    val errors = if (submitted) validateLanForm(form).errors else emptyMap()

    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedButton(
            onClick = {
                if (discovering) return@OutlinedButton
                discovering = true
                discoverFailure = null
                found = null
                scope.launch {
                    onDiscover().fold(
                        onSuccess = { found = it },
                        onFailure = { discoverFailure = it.failureKind() },
                    )
                    discovering = false
                }
            },
            enabled = !discovering,
            modifier = Modifier.fillMaxWidth(),
        ) {
            if (discovering) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                Text(stringResource(R.string.discover_searching), Modifier.padding(start = 8.dp))
            } else {
                Text(stringResource(R.string.action_discover))
            }
        }
        discoverFailure?.let { ErrorNote(it) }
        found?.let { list ->
            if (list.isEmpty()) {
                Text(stringResource(R.string.discover_empty), color = Hearth.colors.text2, style = MaterialTheme.typography.bodyMedium)
            } else {
                list.forEach { item ->
                    DiscoveredRow(item) {
                        form = form.copy(
                            host = item.host,
                            onvifPort = item.onvifPort.toString(),
                            name = form.name.ifBlank { item.name },
                        )
                    }
                }
            }
        }

        FormField(form.name, { form = form.copy(name = it) }, stringResource(R.string.field_name), errors[LanField.NAME])
        FormField(
            form.host,
            { form = form.copy(host = it) },
            stringResource(R.string.field_host),
            errors[LanField.HOST],
            keyboardType = KeyboardType.Uri,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            FormField(
                form.rtspPort,
                { form = form.copy(rtspPort = it) },
                stringResource(R.string.field_rtsp_port),
                errors[LanField.RTSP_PORT],
                Modifier.weight(1f),
                keyboardType = KeyboardType.Number,
            )
            FormField(
                form.onvifPort,
                { form = form.copy(onvifPort = it) },
                stringResource(R.string.field_onvif_port),
                errors[LanField.ONVIF_PORT],
                Modifier.weight(1f),
                keyboardType = KeyboardType.Number,
            )
        }
        FormField(form.username, { form = form.copy(username = it) }, stringResource(R.string.field_username), null, optional = true)
        FormField(
            form.password,
            { form = form.copy(password = it) },
            stringResource(R.string.field_password),
            null,
            secret = true,
            optional = true,
        )
        FormField(form.mainPath, { form = form.copy(mainPath = it) }, stringResource(R.string.field_main_path), null, optional = true)
        FormField(form.subPath, { form = form.copy(subPath = it) }, stringResource(R.string.field_sub_path), null, optional = true)

        failure?.let { ErrorNote(it) }
        BusyButton(stringResource(R.string.action_add), busy) {
            submitted = true
            if (busy || !validateLanForm(form).ok) return@BusyButton
            busy = true
            failure = null
            scope.launch {
                onAddLan(form).fold(
                    onSuccess = { onDone(null) },
                    onFailure = { failure = it.failureKind() },
                )
                busy = false
            }
        }
    }
}

@Composable
private fun CloudSection(
    brand: CameraSource,
    onSignIn: suspend (CameraSource, String, String, String) -> Result<SignInOutcome>,
    onSubmitCode: suspend (String, String) -> Result<SignInOutcome>,
    onDone: (Int?) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var account by remember { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var region by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    var challengeId by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<FailureKind?>(null) }
    var submitted by remember { mutableStateOf(false) }

    val ezviz = brand == CameraSource.EZVIZ
    val waitingForCode = challengeId != null

    // Done clears every secret before leaving; NeedsCode keeps the account for the code step.
    fun handle(outcome: SignInOutcome) {
        when (outcome) {
            is SignInOutcome.Done -> {
                secret = ""
                code = ""
                challengeId = null
                onDone(outcome.camerasAdded)
            }
            is SignInOutcome.NeedsCode -> {
                secret = ""
                code = ""
                challengeId = outcome.challengeId
            }
        }
    }

    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (!waitingForCode) {
            Text(stringResource(R.string.cloud_signin_help), color = Hearth.colors.text2, style = MaterialTheme.typography.bodyMedium)
            FormField(
                account,
                { account = it },
                stringResource(if (ezviz) R.string.cloud_account_ezviz else R.string.cloud_account_imou),
                if (submitted && account.isBlank()) FieldError.REQUIRED else null,
                keyboardType = if (ezviz) KeyboardType.Email else KeyboardType.Ascii,
            )
            FormField(
                secret,
                { secret = it },
                stringResource(if (ezviz) R.string.cloud_secret_ezviz else R.string.cloud_secret_imou),
                if (submitted && secret.isBlank()) FieldError.REQUIRED else null,
                secret = true,
            )
            FormField(
                region,
                { region = it },
                stringResource(R.string.cloud_region),
                null,
                supporting = stringResource(R.string.cloud_region_hint),
                keyboardType = KeyboardType.Uri,
            )
            failure?.let { ErrorNote(it) }
            BusyButton(stringResource(R.string.action_sign_in), busy) {
                submitted = true
                if (busy || account.isBlank() || secret.isBlank()) return@BusyButton
                busy = true
                failure = null
                scope.launch {
                    onSignIn(brand, account.trim(), secret, region.trim()).fold(
                        onSuccess = { handle(it) },
                        onFailure = { failure = it.failureKind() },
                    )
                    busy = false
                }
            }
        } else {
            Text(stringResource(R.string.code_title), color = Hearth.colors.text, style = MaterialTheme.typography.titleMedium)
            Text(stringResource(R.string.code_hint), color = Hearth.colors.text2, style = MaterialTheme.typography.bodyMedium)
            FormField(
                code,
                { code = it },
                stringResource(R.string.field_code),
                if (submitted && code.isBlank()) FieldError.REQUIRED else null,
                keyboardType = KeyboardType.Number,
            )
            failure?.let { ErrorNote(it) }
            BusyButton(stringResource(R.string.action_verify), busy) {
                submitted = true
                val id = challengeId
                if (busy || id == null || code.isBlank()) return@BusyButton
                busy = true
                failure = null
                scope.launch {
                    onSubmitCode(id, code.trim()).fold(
                        onSuccess = { handle(it) },
                        onFailure = { failure = it.failureKind() },
                    )
                    busy = false
                }
            }
        }
    }
}

@Composable
private fun DiscoveredRow(item: DiscoveredUi, onPick: () -> Unit) {
    val colors = Hearth.colors
    val title = item.name.ifBlank { stringResource(R.string.discover_unnamed) }
    val spoken = stringResource(R.string.discover_item_desc, title, item.onvifPort)
    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clickable(role = Role.Button, onClick = onPick)
            .clearAndSetSemantics { contentDescription = "$spoken, ${item.host}"; role = Role.Button }
            .padding(vertical = 6.dp),
    ) {
        Text(title, color = colors.text, style = MaterialTheme.typography.titleSmall)
        Text(item.host, color = colors.text2, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun FormField(
    value: String,
    onChange: (String) -> Unit,
    label: String,
    error: FieldError?,
    modifier: Modifier = Modifier,
    keyboardType: KeyboardType = KeyboardType.Text,
    secret: Boolean = false,
    optional: Boolean = false,
    supporting: String? = null,
) {
    val note = when (error) {
        FieldError.REQUIRED -> stringResource(R.string.error_required)
        FieldError.INVALID_HOST -> stringResource(R.string.error_invalid_host)
        FieldError.INVALID_PORT -> stringResource(R.string.error_invalid_port)
        null -> if (optional) stringResource(R.string.field_optional) else supporting
    }
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        singleLine = true,
        isError = error != null,
        supportingText = note?.let { { Text(it) } },
        visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = KeyboardOptions(
            keyboardType = if (secret) KeyboardType.Password else keyboardType,
            autoCorrectEnabled = false,
            imeAction = ImeAction.Next,
        ),
        modifier = modifier.fillMaxWidth(),
    )
}

@Composable
private fun BusyButton(label: String, busy: Boolean, onClick: () -> Unit) {
    Button(onClick = onClick, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
        if (busy) {
            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = Hearth.colors.onAccent)
            Text(label, Modifier.padding(start = 8.dp))
        } else {
            Text(label)
        }
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 800)
@Composable
private fun AddCameraPreview() {
    PeeperTheme(dark = false) {
        AddCameraScreen(
            onBack = {},
            onAddLan = { Result.success(Unit) },
            onDiscover = { Result.success(emptyList()) },
            onSignIn = { _, _, _, _ -> Result.success(SignInOutcome.Done(0)) },
            onSubmitCode = { _, _ -> Result.success(SignInOutcome.Done(0)) },
            onDone = {},
        )
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 800)
@Composable
private fun AddCameraDarkPreview() {
    PeeperTheme(dark = true) {
        AddCameraScreen(
            onBack = {},
            onAddLan = { Result.success(Unit) },
            onDiscover = { Result.success(emptyList()) },
            onSignIn = { _, _, _, _ -> Result.success(SignInOutcome.Done(0)) },
            onSubmitCode = { _, _ -> Result.success(SignInOutcome.Done(0)) },
            onDone = {},
        )
    }
}
