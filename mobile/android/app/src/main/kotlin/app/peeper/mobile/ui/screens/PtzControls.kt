package app.peeper.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.theme.Hearth
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Half of the engine's -1..1 speed range: slow enough to aim, fast enough to cross the room. */
private const val PTZ_SPEED = 0.5f

/** How long a screen-reader click moves the camera, since it cannot press and hold. */
private const val NUDGE_MS = 400L

/** The PTZ direction pad and zoom buttons; each button moves while held and stops on release. */
@Composable
internal fun PtzControls(
    onMove: (pan: Float, tilt: Float, zoom: Float) -> Unit,
    onStop: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly, verticalAlignment = Alignment.CenterVertically) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            HoldButton(PeeperIcons.ArrowUp, stringResource(R.string.ptz_up), { onMove(0f, PTZ_SPEED, 0f) }, onStop)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                HoldButton(PeeperIcons.ArrowLeft, stringResource(R.string.ptz_left), { onMove(-PTZ_SPEED, 0f, 0f) }, onStop)
                Spacer(Modifier.size(56.dp))
                HoldButton(PeeperIcons.ArrowRight, stringResource(R.string.ptz_right), { onMove(PTZ_SPEED, 0f, 0f) }, onStop)
            }
            HoldButton(PeeperIcons.ArrowDown, stringResource(R.string.ptz_down), { onMove(0f, -PTZ_SPEED, 0f) }, onStop)
        }
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            HoldButton(PeeperIcons.Plus, stringResource(R.string.zoom_in), { onMove(0f, 0f, PTZ_SPEED) }, onStop)
            HoldButton(PeeperIcons.Minus, stringResource(R.string.zoom_out), { onMove(0f, 0f, -PTZ_SPEED) }, onStop)
        }
    }
}

/**
 * Moves while the finger is down and stops on release or when the gesture is cancelled, so a
 * dropped touch can never leave the camera turning.
 */
@Composable
private fun HoldButton(
    icon: ImageVector,
    description: String,
    onPress: () -> Unit,
    onRelease: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = Hearth.colors
    val press by rememberUpdatedState(onPress)
    val release by rememberUpdatedState(onRelease)
    val scope = rememberCoroutineScope()
    var held by remember { mutableStateOf(false) }
    Box(
        modifier
            .size(56.dp)
            .clip(CircleShape)
            .background(if (held) colors.surface3 else colors.surface2)
            .border(1.dp, if (held) colors.accent else colors.line, CircleShape)
            .semantics(mergeDescendants = true) {
                contentDescription = description
                role = Role.Button
                // A screen reader cannot press and hold, so a click nudges the camera briefly.
                onClick {
                    scope.launch {
                        press()
                        delay(NUDGE_MS)
                        release()
                    }
                    true
                }
            }
            .pointerInput(Unit) {
                detectTapGestures(
                    onPress = {
                        held = true
                        try {
                            press()
                            tryAwaitRelease()
                        } finally {
                            held = false
                            release()
                        }
                    },
                )
            },
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = null, tint = colors.text, modifier = Modifier.size(24.dp))
    }
}
