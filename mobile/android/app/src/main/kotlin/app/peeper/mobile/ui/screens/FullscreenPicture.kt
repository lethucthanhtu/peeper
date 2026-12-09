package app.peeper.mobile.ui.screens

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.peeper.mobile.R
import app.peeper.mobile.ui.components.PICTURE_RATIO
import app.peeper.mobile.ui.icons.PeeperIcons

/**
 * The picture alone on black, as large as the screen allows in either orientation, with the
 * system bars hidden until a swipe brings them back (UX-15). Back or the exit button leaves.
 */
@Composable
internal fun FullscreenPicture(onExit: () -> Unit, modifier: Modifier = Modifier, picture: @Composable (Modifier) -> Unit) {
    BackHandler(onBack = onExit)
    HideSystemBars()
    Box(modifier.fillMaxSize().background(Color.Black), contentAlignment = Alignment.Center) {
        picture(Modifier.aspectRatio(PICTURE_RATIO))
        FullscreenButton(
            fullscreen = true,
            onClick = onExit,
            modifier = Modifier.align(Alignment.TopEnd).padding(8.dp),
        )
    }
}

/** Enters or leaves fullscreen; drawn over the picture, so it has its own dark backing. */
@Composable
internal fun FullscreenButton(fullscreen: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    IconButton(onClick = onClick, modifier = modifier.testTag("fullscreen_toggle")) {
        Icon(
            if (fullscreen) PeeperIcons.FullscreenExit else PeeperIcons.Fullscreen,
            contentDescription = stringResource(if (fullscreen) R.string.fullscreen_exit else R.string.fullscreen_enter),
            tint = Color.White,
            modifier = Modifier.clip(CircleShape).background(Color.Black.copy(alpha = 0.7f)).padding(6.dp),
        )
    }
}

/** Hides the status and navigation bars while in the composition; a swipe shows them briefly. */
@Composable
private fun HideSystemBars() {
    val view = LocalView.current
    DisposableEffect(view) {
        val window = view.context.findActivity()?.window
        val controller = window?.let { WindowCompat.getInsetsController(it, view) }
        controller?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller?.hide(WindowInsetsCompat.Type.systemBars())
        onDispose { controller?.show(WindowInsetsCompat.Type.systemBars()) }
    }
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
