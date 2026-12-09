package app.peeper.mobile.ui.screens

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import app.peeper.mobile.R
import app.peeper.mobile.core.model.MAX_CAMERA_NAME_CHARS
import app.peeper.mobile.core.model.RenameError
import app.peeper.mobile.core.model.validateCameraName
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.theme.Hearth

/** Which camera dialog is open. */
private enum class CameraDialog { RENAME, REMOVE }

/**
 * The camera screen's overflow menu: Rename and Remove (UX-17). Rename checks the name the way
 * the engine will before [onRename] is called; Remove asks first and names the camera.
 */
@Composable
internal fun CameraMenu(name: String, onRename: (String) -> Unit, onRemove: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    var dialog by rememberSaveable { mutableStateOf<CameraDialog?>(null) }
    Box {
        IconButton(onClick = { open = true }, modifier = Modifier.testTag("camera_menu")) {
            Icon(PeeperIcons.More, contentDescription = stringResource(R.string.camera_menu))
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.camera_rename)) },
                onClick = {
                    open = false
                    dialog = CameraDialog.RENAME
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.camera_remove), color = Hearth.colors.bad) },
                onClick = {
                    open = false
                    dialog = CameraDialog.REMOVE
                },
            )
        }
    }
    when (dialog) {
        CameraDialog.RENAME -> RenameDialog(
            current = name,
            onDismiss = { dialog = null },
            onConfirm = {
                dialog = null
                onRename(it)
            },
        )
        CameraDialog.REMOVE -> AlertDialog(
            onDismissRequest = { dialog = null },
            title = { Text(stringResource(R.string.camera_remove_title, name)) },
            text = { Text(stringResource(R.string.camera_remove_body)) },
            confirmButton = {
                TextButton(onClick = {
                    dialog = null
                    onRemove()
                }) { Text(stringResource(R.string.action_remove), color = Hearth.colors.bad) }
            },
            dismissButton = {
                TextButton(onClick = { dialog = null }) { Text(stringResource(R.string.action_cancel)) }
            },
        )
        null -> Unit
    }
}

@Composable
private fun RenameDialog(current: String, onDismiss: () -> Unit, onConfirm: (String) -> Unit) {
    var value by rememberSaveable { mutableStateOf(current) }
    val error = validateCameraName(value)
    val name = value.trim()
    val canSave = error == null && name != current
    val submit = { if (canSave) onConfirm(name) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.camera_rename_title)) },
        text = {
            OutlinedTextField(
                value = value,
                onValueChange = { value = it },
                label = { Text(stringResource(R.string.camera_name_label)) },
                singleLine = true,
                isError = error != null,
                supportingText = error?.let { { Text(it.message()) } },
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Sentences,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { submit() }),
            )
        },
        confirmButton = {
            TextButton(onClick = submit, enabled = canSave) {
                Text(stringResource(R.string.action_save))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@Composable
private fun RenameError.message(): String = when (this) {
    RenameError.REQUIRED -> stringResource(R.string.camera_name_required)
    RenameError.TOO_LONG -> stringResource(R.string.camera_name_too_long, MAX_CAMERA_NAME_CHARS)
    RenameError.INVALID -> stringResource(R.string.camera_name_invalid)
}
