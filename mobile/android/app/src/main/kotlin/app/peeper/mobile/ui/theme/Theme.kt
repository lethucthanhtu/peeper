package app.peeper.mobile.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import app.peeper.mobile.core.model.Tone

/** The Hearth design tokens (docs/design/redesign/a-hearth.html), blue accent. */
@Immutable
class HearthColors(
    val bg: Color,
    val surface: Color,
    val surface2: Color,
    val surface3: Color,
    val line: Color,
    val text: Color,
    val text2: Color,
    val text3: Color,
    val ok: Color,
    val warn: Color,
    val bad: Color,
    val off: Color,
    /** Accent for strokes, focus rings, links, and selected tile borders. */
    val accent: Color,
    /** Solid fill for primary actions; kept distinct from the outline/link accent. */
    val accentFill: Color,
    val accentFillHover: Color,
    /** Text on accent fills. */
    val onAccent: Color,
    val accentText: Color,
) {
    fun tone(tone: Tone): Color = when (tone) {
        Tone.ONLINE -> ok
        Tone.BUSY -> warn
        Tone.DANGER -> bad
        Tone.OFFLINE -> off
    }
}

val HearthLight = HearthColors(
    bg = Color(0xFFF6F3EE),
    surface = Color(0xFFFFFFFF),
    surface2 = Color(0xFFEFEBE4),
    surface3 = Color(0xFFE5E0D6),
    line = Color(0xFFE2DDD3),
    text = Color(0xFF1F1D1A),
    text2 = Color(0xFF58534A),
    text3 = Color(0xFF665F55),
    ok = Color(0xFF0E6844),
    warn = Color(0xFF865000),
    bad = Color(0xFFAE2A2A),
    off = Color(0xFF515C6B),
    accent = Color(0xFF1A5FCC),
    accentFill = Color(0xFF2060CE),
    accentFillHover = Color(0xFF1850B4),
    onAccent = Color(0xFFFFFFFF),
    accentText = Color(0xFF1A5FCC),
)

val HearthDark = HearthColors(
    bg = Color(0xFF141517),
    surface = Color(0xFF1C1E21),
    surface2 = Color(0xFF25282C),
    surface3 = Color(0xFF2E3238),
    line = Color(0xFF2F3338),
    text = Color(0xFFECEAE6),
    text2 = Color(0xFFB4B1AA),
    text3 = Color(0xFF9C998F),
    ok = Color(0xFF3DD68C),
    warn = Color(0xFFF5B544),
    bad = Color(0xFFF27B7B),
    off = Color(0xFF9AA3B1),
    accent = Color(0xFF5B9BFF),
    accentFill = Color(0xFF2868D6),
    accentFillHover = Color(0xFF215CC4),
    onAccent = Color(0xFFFFFFFF),
    accentText = Color(0xFF5B9BFF),
)

private val LocalHearth = staticCompositionLocalOf { HearthLight }

object Hearth {
    val colors: HearthColors
        @Composable
        @ReadOnlyComposable
        get() = LocalHearth.current
}

private val HearthShapes = Shapes(
    extraSmall = RoundedCornerShape(6.dp),
    small = RoundedCornerShape(10.dp),
    medium = RoundedCornerShape(12.dp),
    large = RoundedCornerShape(16.dp),
)

@Composable
fun PeeperTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val h = if (dark) HearthDark else HearthLight
    val scheme = if (dark) {
        darkColorScheme(
            primary = h.accentFill, onPrimary = h.onAccent,
            secondaryContainer = h.surface3, onSecondaryContainer = h.text,
            background = h.bg, onBackground = h.text,
            surface = h.surface, onSurface = h.text, onSurfaceVariant = h.text2,
            surfaceVariant = h.surface2, outline = h.line, outlineVariant = h.line,
            error = h.bad,
            surfaceContainer = h.surface, surfaceContainerHigh = h.surface2, surfaceContainerHighest = h.surface3,
        )
    } else {
        lightColorScheme(
            primary = h.accentFill, onPrimary = h.onAccent,
            secondaryContainer = h.surface3, onSecondaryContainer = h.text,
            background = h.bg, onBackground = h.text,
            surface = h.surface, onSurface = h.text, onSurfaceVariant = h.text2,
            surfaceVariant = h.surface2, outline = h.line, outlineVariant = h.line,
            error = h.bad,
            surfaceContainer = h.surface, surfaceContainerHigh = h.surface2, surfaceContainerHighest = h.surface3,
        )
    }
    CompositionLocalProvider(LocalHearth provides h) {
        MaterialTheme(colorScheme = scheme, shapes = HearthShapes, content = content)
    }
}
