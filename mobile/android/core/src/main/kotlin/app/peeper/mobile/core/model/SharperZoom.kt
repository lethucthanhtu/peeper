package app.peeper.mobile.core.model

import java.util.Locale

/**
 * The "Sharper zoom" setting and the zoom maths behind it (ADR-0053). The numbers mirror the
 * desktop `ui/zoom.rs`: scale 1..8, sharpening on from 1.25x and off again below 1.20x.
 */
enum class SharperZoomMode(val storage: String) {
    AUTO("auto"),
    OFF("off"),
    ;

    fun toggled(): SharperZoomMode = if (this == AUTO) OFF else AUTO

    companion object {
        /** Anything unknown or missing is the default, Auto. */
        fun fromStorage(value: String?): SharperZoomMode = entries.firstOrNull { it.storage == value } ?: AUTO
    }
}

const val MIN_ZOOM = 1f
const val MAX_ZOOM = 8f
private const val SHARPEN_ENABLE = 1.25f
private const val SHARPEN_DISABLE = 1.20f
private const val ZOOM_EPS = 1e-3f

/** Sharpening switches on at [SHARPEN_ENABLE] and off at [SHARPEN_DISABLE], so a pinch hovering near the edge does not flicker. */
fun sharpenActive(wasActive: Boolean, scale: Float): Boolean =
    if (wasActive) scale > SHARPEN_DISABLE else scale >= SHARPEN_ENABLE

/**
 * The sharpening pass is an AGSL `RenderEffect` on a `TextureView`, which needs Android 13
 * (API 33). Older phones keep the plain hardware scaler, so they get no chip.
 */
fun sharpPathAvailable(sdkInt: Int): Boolean = sdkInt >= 33

/** Same format as the desktop zoom label: one decimal and a multiplication sign. */
fun zoomLabel(scale: Float): String =
    String.format(Locale.ROOT, "%.1f\u00D7", scale.coerceIn(MIN_ZOOM, MAX_ZOOM))

/**
 * Digital zoom of one picture. [panX] and [panY] are the picture's offset from centre, as a
 * share of the view's width and height. Every operation returns a state whose edges still
 * cover the view.
 */
data class ZoomState(val scale: Float = MIN_ZOOM, val panX: Float = 0f, val panY: Float = 0f) {
    val isZoomed: Boolean get() = scale > MIN_ZOOM + ZOOM_EPS

    /**
     * Multiplies the zoom by [factor] while the point under ([focusX], [focusY]) stays under the
     * finger. The focus is measured from the view's centre, as a share of its size.
     */
    fun zoomBy(factor: Float, focusX: Float, focusY: Float): ZoomState {
        if (!factor.isFinite() || factor <= 0f) return this
        val next = (scale * factor).coerceIn(MIN_ZOOM, MAX_ZOOM)
        val ratio = next / scale
        return ZoomState(next, focusX - (focusX - panX) * ratio, focusY - (focusY - panY) * ratio).clamped()
    }

    /** Moves the picture by ([dx], [dy]), as a share of the view's size. Does nothing at 1x. */
    fun panBy(dx: Float, dy: Float): ZoomState =
        if (!isZoomed) this else copy(panX = panX + dx, panY = panY + dy).clamped()

    fun reset(): ZoomState = ZoomState()

    private fun clamped(): ZoomState {
        if (scale <= MIN_ZOOM + ZOOM_EPS) return ZoomState()
        val limit = (scale - 1f) / 2f
        return copy(panX = panX.coerceIn(-limit, limit), panY = panY.coerceIn(-limit, limit))
    }
}

/** The small chip next to the zoom level; tapping it flips the setting. */
enum class SharpChip(val labelKey: StringKey) {
    ON(StringKey.SHARP_ON),
    OFF(StringKey.SHARP_OFF),
    ;

    /** The setting the chip's tap moves to. */
    fun tapped(): SharperZoomMode = if (this == ON) SharperZoomMode.OFF else SharperZoomMode.AUTO
}

fun SharpChip.label(catalog: StringCatalog): String = catalog.get(labelKey)

/**
 * The chip while the zoom is past the sharpening threshold ([pastThreshold], from
 * [sharpenActive]) and the sharp path exists; null otherwise. Below the threshold nothing is
 * sharpened, so the chip stays hidden rather than claim a sharper picture.
 */
fun sharpChip(mode: SharperZoomMode, pastThreshold: Boolean, available: Boolean): SharpChip? = when {
    !available || !pastThreshold -> null
    mode == SharperZoomMode.AUTO -> SharpChip.ON
    else -> SharpChip.OFF
}
