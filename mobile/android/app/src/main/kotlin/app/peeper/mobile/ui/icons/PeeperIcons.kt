package app.peeper.mobile.ui.icons

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp
import app.peeper.mobile.core.model.TileIcon

/** Line icons in the desktop app's style: 24 dp viewport, 1.75 stroke, round caps and joins. */
object PeeperIcons {
    val Video = line(
        "Video",
        "M15 10l4.55-2.28A1 1 0 0 1 21 8.62v6.76a1 1 0 0 1-1.45.9L15 14",
        "M5 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z",
    )
    val Moon = line("Moon", "M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9z")
    val Siren = line(
        "Siren",
        "M7 18v-6a5 5 0 0 1 10 0v6",
        "M5 21h14v-1a2 2 0 0 0-2-2H7a2 2 0 0 0-2 2z",
        "M12 2v2", "M4.5 5.5L6 7", "M19.5 5.5L18 7", "M2 12h2", "M20 12h2",
    )
    val CloudOff = line(
        "CloudOff",
        "M3 3l18 18",
        "M17.5 17H7a4 4 0 0 1-.9-7.9",
        "M9.2 5.4A6 6 0 0 1 17.6 9.6 4.5 4.5 0 0 1 21 14.5",
    )
    val Minus = line("Minus", "M5 12h14")
    val Check = line("Check", "M20 6L9 17l-5-5")
    val Plus = line("Plus", "M12 5v14", "M5 12h14")
    val Camera = line(
        "Camera",
        "M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3z",
        "M12 17a4 4 0 1 0 0-8 4 4 0 0 0 0 8z",
    )
    val Refresh = line("Refresh", "M21 12a9 9 0 1 1-3-6.7L21 8", "M21 3v5h-5")
    val Warning = line("Warning", "M12 3l10 18H2z", "M12 10v5", "M12 18h.01")
    val Bell = line("Bell", "M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9", "M10.3 21a1.9 1.9 0 0 0 3.4 0")
    val Gear = line(
        "Gear",
        "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
        "M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z",
    )
    val ArrowBack = line("ArrowBack", "M19 12H5", "M12 19l-7-7 7-7")
    val ArrowUp = line("ArrowUp", "M12 19V5", "M5 12l7-7 7 7")
    val ArrowDown = line("ArrowDown", "M12 5v14", "M19 12l-7 7-7-7")
    val ArrowLeft = line("ArrowLeft", "M19 12H5", "M12 19l-7-7 7-7")
    val ArrowRight = line("ArrowRight", "M5 12h14", "M12 5l7 7-7 7")
    val Fullscreen = line("Fullscreen", "M4 9V4h5", "M20 9V4h-5", "M4 15v5h5", "M20 15v5h-5")
    val FullscreenExit = line("FullscreenExit", "M9 4v5H4", "M15 4v5h5", "M9 20v-5H4", "M15 20v-5h5")
    val More = line("More", "M12 5h.01", "M12 12h.01", "M12 19h.01")
    val Info = line("Info", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z", "M12 11v5", "M12 8h.01")
}

fun TileIcon.vector(): ImageVector = when (this) {
    TileIcon.VIDEO -> PeeperIcons.Video
    TileIcon.REFRESH -> PeeperIcons.Refresh
    TileIcon.MOON -> PeeperIcons.Moon
    TileIcon.WARNING -> PeeperIcons.Warning
    TileIcon.SIREN -> PeeperIcons.Siren
    TileIcon.CLOUD_OFF -> PeeperIcons.CloudOff
    TileIcon.MINUS -> PeeperIcons.Minus
}

private fun line(name: String, vararg paths: String): ImageVector {
    val builder = ImageVector.Builder(
        name = name,
        defaultWidth = 24.dp,
        defaultHeight = 24.dp,
        viewportWidth = 24f,
        viewportHeight = 24f,
    )
    for (d in paths) {
        builder.addPath(
            pathData = PathParser().parsePathString(d).toNodes(),
            stroke = SolidColor(Color.Black),
            strokeLineWidth = 1.75f,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
        )
    }
    return builder.build()
}
