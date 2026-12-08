package app.peeper.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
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
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.video.DecoderChoice
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.ui.FakeData
import app.peeper.mobile.ui.components.BackButton
import app.peeper.mobile.ui.components.ScreenHeader
import app.peeper.mobile.ui.components.StateLabel
import app.peeper.mobile.ui.describe
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.rememberCatalog
import app.peeper.mobile.ui.theme.Hearth
import app.peeper.mobile.ui.theme.PeeperTheme
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Half of the engine's -1..1 speed range: slow enough to aim, fast enough to cross the room. */
private const val PTZ_SPEED = 0.5f

/** How long a screen-reader click moves the camera, since it cannot press and hold. */
private const val NUDGE_MS = 400L

/**
 * One camera: main stream, snapshot button and, when the camera has PTZ, a direction pad and
 * zoom buttons. [video] draws the live picture into the box it is given; [decoder], when a
 * picture plays, is named under it.
 */
@Composable
fun SingleCameraScreen(
    camera: CameraUi?,
    catalog: StringCatalog,
    onBack: () -> Unit,
    onSnapshot: () -> Unit,
    snapshotBusy: Boolean,
    onPtzMove: (pan: Float, tilt: Float, zoom: Float) -> Unit,
    onPtzStop: () -> Unit,
    modifier: Modifier = Modifier,
    decoder: DecoderChoice? = null,
    video: @Composable (Modifier) -> Unit = {},
) {
    val colors = Hearth.colors
    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        ScreenHeader(title = camera?.name.orEmpty(), navigation = { BackButton(onBack) })
        if (camera == null) return@Column

        StateLabel(camera.state, catalog, Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp))

        val pictureModifier = Modifier.fillMaxWidth().aspectRatio(16f / 9f)
        if (camera.hasLive) {
            video(pictureModifier)
        } else {
            Box(pictureModifier.background(colors.surface3), contentAlignment = Alignment.Center) {
                Text(
                    stringResource(R.string.camera_no_live),
                    color = colors.text2,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(16.dp),
                )
            }
        }

        if (camera.hasLive && decoder != null) {
            val spoken = stringResource(R.string.camera_decoder, decoder.describe(spoken = true))
            Text(
                stringResource(R.string.camera_decoder, decoder.describe()),
                color = if (decoder.warn && decoder.fallback != null) colors.warn else colors.text2,
                style = MaterialTheme.typography.bodySmall,
                // Polite: a fallback mid-stream is announced without cutting off what is being read.
                modifier = Modifier
                    .padding(horizontal = 16.dp, vertical = 8.dp)
                    .semantics {
                        contentDescription = spoken
                        liveRegion = LiveRegionMode.Polite
                    },
            )
        }

        FilledTonalButton(
            onClick = onSnapshot,
            enabled = camera.hasLive && !snapshotBusy,
            modifier = Modifier.padding(16.dp).fillMaxWidth(),
        ) {
            Icon(PeeperIcons.Camera, contentDescription = null, modifier = Modifier.size(18.dp))
            Text(stringResource(R.string.snapshot_action), modifier = Modifier.padding(start = 8.dp))
        }

        if (camera.hasPtz) {
            PtzControls(onPtzMove, onPtzStop, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        }
    }
}

@Composable
private fun PtzControls(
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

@Preview(showBackground = true, widthDp = 360, heightDp = 720)
@Composable
private fun SingleCameraPreview() {
    PeeperTheme(dark = false) {
        SingleCameraScreen(
            camera = FakeData.cameras.first(),
            catalog = rememberCatalog(),
            onBack = {},
            onSnapshot = {},
            snapshotBusy = false,
            onPtzMove = { _, _, _ -> },
            onPtzStop = {},
            decoder = DecoderChoice("c2.qti.avc.decoder", hardware = true, fallback = null, warn = false),
            video = { Box(it.background(Hearth.colors.surface3)) },
        )
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 480)
@Composable
private fun SingleCameraNoLiveDarkPreview() {
    PeeperTheme(dark = true) {
        SingleCameraScreen(
            camera = FakeData.cameras[3],
            catalog = rememberCatalog(),
            onBack = {},
            onSnapshot = {},
            snapshotBusy = false,
            onPtzMove = { _, _, _ -> },
            onPtzStop = {},
        )
    }
}
