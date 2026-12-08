package app.peeper.mobile.video

import android.graphics.Outline
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewOutlineProvider
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.peeper.mobile.R
import app.peeper.mobile.core.model.EndReason
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.engine.EngineRepository

/**
 * Live video from one camera in a SurfaceView, for as long as the screen is resumed.
 *
 * The stream starts when the host resumes and stops when it pauses or leaves the composition,
 * so nothing keeps streaming in the background. [topCornerRadius] rounds the picture's top
 * corners (a SurfaceView is a separate layer and ignores Compose clipping). [decoders] holds the
 * decoder choice, and a change of it restarts the picture. Tiles pass
 * [showEnd] = false: their state label already says what is wrong.
 */
@Composable
fun LiveVideo(
    repository: EngineRepository,
    decoders: DecoderSettings,
    cameraId: String,
    mainStream: Boolean,
    modifier: Modifier = Modifier,
    topCornerRadius: Dp = 0.dp,
    showEnd: Boolean = true,
) {
    var end by remember { mutableStateOf<EndReason?>(null) }
    val sink = remember { DecoderSink(decoders) { reason -> end = reason } }
    // A decoder change restarts the picture so it takes effect now.
    val mode by decoders.mode.collectAsStateWithLifecycle()

    LifecycleResumeEffect(cameraId, mainStream, mode) {
        end = null
        val engineSink = sink.open()
        val session = repository.openLive(cameraId, mainStream, engineSink) { kind -> sink.fail(kind.toEndReason()) }
        onPauseOrDispose {
            sink.close()
            session.stop()
        }
    }

    val radiusPx = with(LocalDensity.current) { topCornerRadius.toPx() }
    Box(modifier.background(Color.Black), contentAlignment = Alignment.Center) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { context ->
                SurfaceView(context).apply {
                    holder.addCallback(object : SurfaceHolder.Callback {
                        override fun surfaceCreated(holder: SurfaceHolder) = sink.setSurface(holder.surface)
                        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) =
                            sink.setSurface(holder.surface)

                        override fun surfaceDestroyed(holder: SurfaceHolder) = sink.setSurface(null)
                    })
                }
            },
            update = { view -> view.roundTop(radiusPx) },
        )
        val message = if (showEnd) end.messageRes() else null
        if (message != null) {
            Text(
                text = stringResource(message),
                color = Color.White,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(12.dp),
            )
        }
    }
}

private fun View.roundTop(radiusPx: Float) {
    if (radiusPx <= 0f) {
        clipToOutline = false
        return
    }
    outlineProvider = object : ViewOutlineProvider() {
        override fun getOutline(view: View, outline: Outline) {
            // Extend the rounded rectangle below the view so only the top corners are rounded.
            outline.setRoundRect(0, 0, view.width, view.height + radiusPx.toInt(), radiusPx)
        }
    }
    clipToOutline = true
}

private fun FailureKind.toEndReason(): EndReason = when (this) {
    FailureKind.AUTH -> EndReason.AUTH_FAILED
    FailureKind.UNREACHABLE, FailureKind.NOT_FOUND -> EndReason.OFFLINE
    FailureKind.UNSUPPORTED -> EndReason.UNSUPPORTED
    FailureKind.INVALID_INPUT, FailureKind.INTERNAL -> EndReason.ERROR
}

private fun EndReason?.messageRes(): Int? = when (this) {
    null, EndReason.STOPPED -> null
    EndReason.OFFLINE -> R.string.video_end_offline
    EndReason.AUTH_FAILED -> R.string.video_end_auth
    EndReason.UNSUPPORTED -> R.string.video_end_unsupported
    EndReason.ERROR -> R.string.video_end_error
}
