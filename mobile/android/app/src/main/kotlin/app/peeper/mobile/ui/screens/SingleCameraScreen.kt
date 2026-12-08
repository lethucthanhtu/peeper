package app.peeper.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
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
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.peeper.mobile.R
import app.peeper.mobile.core.video.DecoderChoice
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.SharpChip
import app.peeper.mobile.core.model.SharperZoomMode
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.ZoomState
import app.peeper.mobile.core.model.label
import app.peeper.mobile.core.model.sharpChip
import app.peeper.mobile.core.model.sharpenActive
import app.peeper.mobile.core.model.zoomLabel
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
 * zoom buttons. [video] draws the live picture into the box it is given, at the zoom and with
 * the sharpening it is told to use; [decoder], when a picture plays, is named under it.
 *
 * The picture zooms by pinch (1x to 8x), pans by drag while zoomed and resets on a double tap.
 * While zoomed, a small chip shows the zoom level and the "Sharper zoom" state ([sharperZoom]);
 * tapping it flips Auto and Off through [onSharperZoomChange]. [sharpAvailable] is false on
 * phones that cannot run the sharpen shader, and the chip is then left out.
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
    sharperZoom: SharperZoomMode = SharperZoomMode.AUTO,
    onSharperZoomChange: (SharperZoomMode) -> Unit = {},
    sharpAvailable: Boolean = false,
    video: @Composable (modifier: Modifier, zoom: ZoomState, sharpen: Boolean) -> Unit = { _, _, _ -> },
) {
    val colors = Hearth.colors
    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        ScreenHeader(title = camera?.name.orEmpty(), navigation = { BackButton(onBack) })
        if (camera == null) return@Column

        StateLabel(camera.state, catalog, Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp))

        val pictureModifier = Modifier.fillMaxWidth().aspectRatio(16f / 9f)
        if (camera.hasLive) {
            var zoom by remember(camera.id) { mutableStateOf(ZoomState()) }
            var wasPast by remember { mutableStateOf(false) }
            val pastThreshold = sharpenActive(wasPast, zoom.scale)
            SideEffect { wasPast = pastThreshold }
            val sharpen = sharpAvailable && sharperZoom == SharperZoomMode.AUTO && pastThreshold
            ZoomablePicture(
                zoom = zoom,
                onZoom = { zoom = it },
                chip = sharpChip(sharperZoom, pastThreshold, sharpAvailable),
                catalog = catalog,
                onChipTap = { onSharperZoomChange(it.tapped()) },
                modifier = pictureModifier,
            ) { m -> video(m, zoom, sharpen) }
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

/** One screen-reader zoom step, and one pan step as a fraction of the picture. */
private const val ZOOM_STEP = 1.25f
private const val PAN_STEP = 0.2f

/**
 * The picture with its touch handling and the zoom overlay. One finger scrolls the page while
 * at 1x; two fingers pinch, and once zoomed one finger pans. A double tap resets.
 */
@Composable
private fun ZoomablePicture(
    zoom: ZoomState,
    onZoom: (ZoomState) -> Unit,
    chip: SharpChip?,
    catalog: StringCatalog,
    onChipTap: (SharpChip) -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable (Modifier) -> Unit,
) {
    val current by rememberUpdatedState(zoom)
    val resetLabel = stringResource(R.string.zoom_reset_action)
    val zoomInLabel = stringResource(R.string.zoom_in)
    val zoomOutLabel = stringResource(R.string.zoom_out)
    val panLabels = listOf(
        stringResource(R.string.zoom_pan_left) to Offset(PAN_STEP, 0f),
        stringResource(R.string.zoom_pan_right) to Offset(-PAN_STEP, 0f),
        stringResource(R.string.zoom_pan_up) to Offset(0f, PAN_STEP),
        stringResource(R.string.zoom_pan_down) to Offset(0f, -PAN_STEP),
    )
    val hint = stringResource(R.string.zoom_picture_hint)
    val levelDesc = if (zoom.isZoomed) stringResource(R.string.zoom_level_desc, zoomLabel(zoom.scale)) else ""
    Box(modifier.clip(androidx.compose.ui.graphics.RectangleShape)) {
        // The gestures and the screen-reader node sit on a leaf that wraps only the picture, so
        // the zoom pill and the chip stay their own focus stops and the picture always has a name.
        Box(
            Modifier
                .fillMaxSize()
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { onZoom(current.reset()) }) }
                .pointerInput(Unit) {
                    awaitEachGesture {
                        awaitFirstDown(requireUnconsumed = false)
                        do {
                            val event = awaitPointerEvent(PointerEventPass.Main)
                            val fingers = event.changes.count { it.pressed }
                            if (fingers >= 2 || current.isZoomed) {
                                val w = size.width.toFloat().coerceAtLeast(1f)
                                val h = size.height.toFloat().coerceAtLeast(1f)
                                val factor = event.calculateZoom()
                                val pan = event.calculatePan()
                                val centroid = event.calculateCentroid()
                                if (factor != 1f || pan != Offset.Zero) {
                                    var next = current
                                    if (factor != 1f && centroid.isSpecified) {
                                        next = next.zoomBy(factor, (centroid.x - w / 2f) / w, (centroid.y - h / 2f) / h)
                                    }
                                    next = next.panBy(pan.x / w, pan.y / h)
                                    onZoom(next)
                                    event.changes.forEach { if (it.positionChanged()) it.consume() }
                                }
                            }
                        } while (event.changes.any { it.pressed && !it.changedToUp() })
                    }
                }
                .semantics {
                    contentDescription = hint
                    stateDescription = levelDesc
                    // Every gesture has a screen-reader action too (WCAG 2.5.1). A pan moves the
                    // view the way a finger drag does: "left" shows more of the left side.
                    customActions = buildList {
                        add(CustomAccessibilityAction(zoomInLabel) { onZoom(current.zoomBy(ZOOM_STEP, 0f, 0f)); true })
                        if (zoom.isZoomed) {
                            add(CustomAccessibilityAction(zoomOutLabel) { onZoom(current.zoomBy(1f / ZOOM_STEP, 0f, 0f)); true })
                            panLabels.forEach { (label, d) ->
                                add(CustomAccessibilityAction(label) { onZoom(current.panBy(d.x, d.y)); true })
                            }
                            add(CustomAccessibilityAction(resetLabel) { onZoom(current.reset()); true })
                        }
                    }
                },
        ) {
            content(Modifier.fillMaxSize())
        }
        if (zoom.isZoomed) {
            Row(
                Modifier.align(Alignment.BottomStart).padding(start = 8.dp, bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OverlayPill(
                    text = zoomLabel(zoom.scale),
                    modifier = Modifier.semantics { contentDescription = levelDesc },
                )
                if (chip != null) {
                    // The spoken name is the visible label (WCAG 2.5.3); on/off is the state and
                    // the click label says what a double-tap does.
                    val on = chip == SharpChip.ON
                    val state = stringResource(if (on) R.string.sharp_chip_state_on else R.string.sharp_chip_state_off)
                    val action = stringResource(if (on) R.string.sharp_chip_turn_off else R.string.sharp_chip_turn_on)
                    OverlayPill(
                        text = chip.label(catalog),
                        modifier = Modifier
                            .clickable(role = Role.Button, onClickLabel = action) { onChipTap(chip) }
                            .semantics { stateDescription = state },
                        quiet = chip == SharpChip.OFF,
                    )
                }
            }
        }
    }
}

/** A small translucent label over the picture; the outer box keeps a 48 dp touch target. */
@Composable
private fun OverlayPill(text: String, modifier: Modifier = Modifier, quiet: Boolean = false) {
    Box(modifier.minimumInteractiveComponentSize(), contentAlignment = Alignment.Center) {
        Text(
            text,
            // Over a white picture the 0.7 scrim keeps even the quiet text above 4.5:1.
            color = Color.White.copy(alpha = if (quiet) 0.85f else 0.95f),
            fontSize = 12.sp,
            modifier = Modifier
                .clip(CircleShape)
                .background(Color.Black.copy(alpha = 0.7f))
                .padding(horizontal = 10.dp, vertical = 4.dp),
        )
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
            video = { m, _, _ -> Box(m.background(Hearth.colors.surface3)) },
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
