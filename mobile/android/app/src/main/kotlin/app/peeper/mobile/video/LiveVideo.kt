package app.peeper.mobile.video

import android.graphics.Outline
import android.graphics.SurfaceTexture
import android.os.Build
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.TextureView
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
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
import app.peeper.mobile.core.model.ZoomState
import app.peeper.mobile.engine.EngineRepository

/**
 * Live video from one camera, for as long as the screen is resumed.
 *
 * The stream starts when the host resumes and stops when it pauses or leaves the composition,
 * so nothing keeps streaming in the background. [topCornerRadius] rounds the picture's top
 * corners (a SurfaceView is a separate layer and ignores Compose clipping). [decoders] holds the
 * decoder choice, and a change of it restarts the picture. Tiles pass
 * [showEnd] = false: their state label already says what is wrong. Where the end message
 * shows, a Try again button under it restarts the stream.
 *
 * Tiles draw into a SurfaceView, the cheapest path. The single-camera screen passes
 * [zoomable] = true and gets a TextureView instead, which is an ordinary view: [zoom] scales
 * and pans it, the parent clips it, and on Android 13 and newer [sharpen] runs a light
 * sharpen shader over the scaled picture. [zoomable] is read once, because changing the view
 * type would restart the decoder.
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
    zoomable: Boolean = false,
    zoom: ZoomState = ZoomState(),
    sharpen: Boolean = false,
) {
    var end by remember { mutableStateOf<EndReason?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    val sink = remember { DecoderSink(decoders) { reason -> end = reason } }
    // A decoder change restarts the picture so it takes effect now.
    val mode by decoders.mode.collectAsStateWithLifecycle()

    LifecycleResumeEffect(cameraId, mainStream, mode, attempt) {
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
                if (zoomable) {
                    FrameLayout(context).apply {
                        addView(textureVideo(context, sink), ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
                    }
                } else {
                    surfaceVideo(context, sink)
                }
            },
            update = { view ->
                if (view is FrameLayout) {
                    view.applyZoom(zoom, sharpen)
                } else {
                    view.roundTop(radiusPx)
                }
            },
        )
        val message = if (showEnd) end.messageRes() else null
        if (message != null) {
            Column(
                Modifier.padding(12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(text = stringResource(message), color = Color.White, textAlign = TextAlign.Center)
                OutlinedButton(onClick = { attempt++ }) {
                    Text(stringResource(R.string.action_retry), color = Color.White)
                }
            }
        }
    }
}

private fun surfaceVideo(context: android.content.Context, sink: DecoderSink): SurfaceView =
    SurfaceView(context).apply {
        holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) = sink.setSurface(holder.surface)
            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) =
                sink.setSurface(holder.surface)

            override fun surfaceDestroyed(holder: SurfaceHolder) = sink.setSurface(null)
        })
    }

private fun textureVideo(context: android.content.Context, sink: DecoderSink): TextureView =
    TextureView(context).apply {
        surfaceTextureListener = object : TextureView.SurfaceTextureListener {
            private var surface: Surface? = null

            override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
                val created = Surface(texture)
                surface = created
                sink.setSurface(created)
            }

            override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) = Unit

            override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
                sink.setSurface(null)
                surface?.release()
                surface = null
                return true
            }

            override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit
        }
    }

/** Zooms the video child of a [FrameLayout] host (the parent clips it) and switches the sharpen shader. */
private fun FrameLayout.applyZoom(zoom: ZoomState, sharpen: Boolean) {
    val video = getChildAt(0) ?: return
    video.scaleX = zoom.scale
    video.scaleY = zoom.scale
    video.translationX = zoom.panX * width
    video.translationY = zoom.panY * height
    if (Build.VERSION.SDK_INT >= 33 && tag != sharpen) {
        setRenderEffect(if (sharpen) SharpenEffect.create() else null)
        tag = sharpen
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
