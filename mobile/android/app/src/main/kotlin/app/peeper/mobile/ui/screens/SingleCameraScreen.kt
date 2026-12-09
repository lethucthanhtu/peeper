package app.peeper.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.SharperZoomMode
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.ZoomState
import app.peeper.mobile.core.model.notOnMobile
import app.peeper.mobile.core.model.sharpChip
import app.peeper.mobile.core.model.sharpenActive
import app.peeper.mobile.core.video.DecoderChoice
import app.peeper.mobile.ui.FakeData
import app.peeper.mobile.ui.components.BackButton
import app.peeper.mobile.ui.components.EmptyState
import app.peeper.mobile.ui.components.PICTURE_RATIO
import app.peeper.mobile.ui.components.ScreenHeader
import app.peeper.mobile.ui.components.StateLabel
import app.peeper.mobile.ui.describe
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.plainWords
import app.peeper.mobile.ui.rememberCatalog
import app.peeper.mobile.ui.theme.Hearth
import app.peeper.mobile.ui.theme.PeeperTheme

/**
 * One camera: main stream, snapshot button and, when the camera has PTZ, a direction pad and
 * zoom buttons. [video] draws the live picture into the box it is given, at the zoom and with
 * the sharpening it is told to use; [decoder], when a picture plays, is named under it in plain
 * words with the codec name below.
 *
 * The picture zooms by pinch (1x to 8x), pans by drag while zoomed and resets on a double tap.
 * While zoomed, a small chip shows the zoom level and the "Sharper zoom" state ([sharperZoom]);
 * tapping it flips Auto and Off through [onSharperZoomChange]. [sharpAvailable] is false on
 * phones that cannot run the sharpen shader, and the chip is then left out.
 *
 * [fullscreen] shows the picture alone on black with the system bars hidden; the stream keeps
 * playing across the switch. The header menu renames ([onRename]) and removes ([onRemove]) the
 * camera, and a card names the desktop features the phone does not have yet. When [camera] is
 * null (removed, or a stale link) the screen says so and offers the way back.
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
    fullscreen: Boolean = false,
    onFullscreenChange: (Boolean) -> Unit = {},
    onRename: (String) -> Unit = {},
    onRemove: () -> Unit = {},
    video: @Composable (modifier: Modifier, zoom: ZoomState, sharpen: Boolean) -> Unit = { _, _, _ -> },
) {
    if (camera == null) {
        MissingCamera(onBack, modifier)
        return
    }

    var zoom by remember(camera.id) { mutableStateOf(ZoomState()) }
    var wasPast by remember { mutableStateOf(false) }
    val pastThreshold = sharpenActive(wasPast, zoom.scale)
    SideEffect { wasPast = pastThreshold }
    val sharpen = sharpAvailable && sharperZoom == SharperZoomMode.AUTO && pastThreshold
    // Movable, so entering or leaving fullscreen moves the playing view instead of restarting it.
    val currentVideo by rememberUpdatedState(video)
    val stream = remember(camera.id) {
        movableContentOf { m: Modifier, z: ZoomState, s: Boolean -> currentVideo(m, z, s) }
    }
    val picture: @Composable (Modifier) -> Unit = { m ->
        ZoomablePicture(
            zoom = zoom,
            onZoom = { zoom = it },
            chip = sharpChip(sharperZoom, pastThreshold, sharpAvailable),
            catalog = catalog,
            onChipTap = { onSharperZoomChange(it.tapped()) },
            modifier = m,
        ) { inner -> stream(inner, zoom, sharpen) }
    }

    if (fullscreen && camera.hasLive) {
        FullscreenPicture(onExit = { onFullscreenChange(false) }, modifier = modifier, picture = picture)
        return
    }

    val colors = Hearth.colors
    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        ScreenHeader(
            title = camera.name,
            navigation = { BackButton(onBack) },
            actions = { CameraMenu(camera.name, onRename, onRemove) },
        )
        StateLabel(camera.state, catalog, Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp))

        val pictureModifier = Modifier.fillMaxWidth().aspectRatio(PICTURE_RATIO)
        if (camera.hasLive) {
            Box(pictureModifier) {
                picture(Modifier.fillMaxSize())
                FullscreenButton(
                    fullscreen = false,
                    onClick = { onFullscreenChange(true) },
                    modifier = Modifier.align(Alignment.TopEnd).padding(4.dp),
                )
            }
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

        if (camera.hasLive && decoder != null) DecoderLine(decoder)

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

        NotOnMobileCard(remember(camera.hasPtz) { notOnMobile(camera) }, Modifier.padding(16.dp))
    }
}

/** "Video playback: Hardware" first, and the codec name in a smaller line (UX-59). */
@Composable
private fun DecoderLine(decoder: DecoderChoice) {
    val colors = Hearth.colors
    val spoken = stringResource(R.string.camera_decoder, decoder.describe(spoken = true))
    // Polite: a fallback mid-stream is announced without cutting off what is being read.
    Column(
        Modifier
            .padding(horizontal = 16.dp, vertical = 8.dp)
            .semantics(mergeDescendants = true) {
                contentDescription = spoken
                liveRegion = LiveRegionMode.Polite
            },
    ) {
        Text(
            stringResource(R.string.camera_playback, decoder.plainWords()),
            color = if (decoder.warn && decoder.fallback != null) colors.warn else colors.text2,
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            stringResource(R.string.camera_decoder, decoder.name),
            color = colors.text3,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

/** The camera is gone: removed here or on another screen, or the link was stale. */
@Composable
private fun MissingCamera(onBack: () -> Unit, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxSize()) {
        ScreenHeader(title = "", navigation = { BackButton(onBack) })
        EmptyState(
            title = stringResource(R.string.camera_missing_title),
            body = stringResource(R.string.camera_missing_body),
            action = { OutlinedButton(onClick = onBack) { Text(stringResource(R.string.camera_missing_action)) } },
        )
    }
}

@Preview(showBackground = true, widthDp = 360, heightDp = 900)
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

@Preview(showBackground = true, widthDp = 720, heightDp = 360)
@Composable
private fun SingleCameraFullscreenPreview() {
    PeeperTheme(dark = true) {
        SingleCameraScreen(
            camera = FakeData.cameras.first(),
            catalog = rememberCatalog(),
            onBack = {},
            onSnapshot = {},
            snapshotBusy = false,
            onPtzMove = { _, _, _ -> },
            onPtzStop = {},
            fullscreen = true,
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

@Preview(showBackground = true, widthDp = 360, heightDp = 480)
@Composable
private fun MissingCameraPreview() {
    PeeperTheme(dark = false) {
        SingleCameraScreen(
            camera = null,
            catalog = rememberCatalog(),
            onBack = {},
            onSnapshot = {},
            snapshotBusy = false,
            onPtzMove = { _, _, _ -> },
            onPtzStop = {},
        )
    }
}
