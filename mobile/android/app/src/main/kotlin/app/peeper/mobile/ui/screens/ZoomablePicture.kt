package app.peeper.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.peeper.mobile.R
import app.peeper.mobile.core.model.SharpChip
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.ZoomState
import app.peeper.mobile.core.model.label
import app.peeper.mobile.core.model.zoomLabel

/** One screen-reader zoom step, and one pan step as a fraction of the picture. */
private const val ZOOM_STEP = 1.25f
private const val PAN_STEP = 0.2f

/**
 * The picture with its touch handling and the zoom overlay. One finger scrolls the page while
 * at 1x; two fingers pinch, and once zoomed one finger pans. A double tap resets.
 */
@Composable
internal fun ZoomablePicture(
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
    Box(modifier.clip(RectangleShape)) {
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
