package app.peeper.mobile.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.peeper.mobile.R
import app.peeper.mobile.SnapshotSaver
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.sharpPathAvailable
import app.peeper.mobile.engine.EngineRepository
import app.peeper.mobile.settings.SettingsStore
import app.peeper.mobile.ui.screens.SingleCameraScreen
import app.peeper.mobile.video.DecoderSettings
import app.peeper.mobile.video.LiveVideo
import kotlinx.coroutines.launch

/**
 * The single-camera screen wired to the engine: snapshots (with the storage prompt on Android 9
 * and older), PTZ, fullscreen, rename and remove. [onRemoved] runs after a remove succeeded; the
 * caller leaves the screen and says so, since this screen's scope ends with it.
 */
@Composable
internal fun CameraRoute(
    repository: EngineRepository,
    decoders: DecoderSettings,
    cameraId: String,
    camera: CameraUi?,
    snackbar: SnackbarHostState,
    settings: SettingsStore,
    onBack: () -> Unit,
    onRemoved: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val catalog = rememberCatalog()
    val decoder by decoders.active.collectAsStateWithLifecycle()
    var busy by remember { mutableStateOf(false) }
    // Survives rotation, so turning the phone keeps the picture full screen.
    var fullscreen by rememberSaveable { mutableStateOf(false) }
    // A photo waiting for the storage permission prompt on Android 9 and older.
    var pending by remember { mutableStateOf<ByteArray?>(null) }

    suspend fun say(message: Int) {
        snackbar.showSnackbar(context.getString(message))
    }

    suspend fun save(jpeg: ByteArray) {
        say(if (runCatching { SnapshotSaver.save(context, jpeg) }.isSuccess) R.string.snapshot_saved else R.string.snapshot_failed)
    }

    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val jpeg = pending
        pending = null
        scope.launch {
            if (granted && jpeg != null) save(jpeg) else say(R.string.snapshot_failed)
            busy = false
        }
    }

    fun snapshot() {
        if (busy) return
        busy = true
        scope.launch {
            repository.snapshot(cameraId).fold(
                onSuccess = { jpeg ->
                    val allowed = !SnapshotSaver.needsPermission() ||
                        ContextCompat.checkSelfPermission(context, Manifest.permission.WRITE_EXTERNAL_STORAGE) ==
                        PackageManager.PERMISSION_GRANTED
                    if (allowed) {
                        save(jpeg)
                        busy = false
                    } else {
                        pending = jpeg
                        permission.launch(Manifest.permission.WRITE_EXTERNAL_STORAGE)
                    }
                },
                onFailure = {
                    say(R.string.snapshot_failed)
                    busy = false
                },
            )
        }
    }

    SingleCameraScreen(
        camera = camera,
        catalog = catalog,
        onBack = onBack,
        decoder = decoder,
        snapshotBusy = busy,
        onSnapshot = ::snapshot,
        onPtzMove = { pan, tilt, zoom -> repository.ptzMove(cameraId, pan, tilt, zoom) },
        onPtzStop = { repository.ptzStop(cameraId) },
        sharperZoom = settings.sharperZoom,
        onSharperZoomChange = settings::updateSharperZoom,
        sharpAvailable = sharpPathAvailable(Build.VERSION.SDK_INT),
        fullscreen = fullscreen,
        onFullscreenChange = { fullscreen = it },
        onRename = { name ->
            scope.launch {
                say(if (repository.renameCamera(cameraId, name).isSuccess) R.string.camera_renamed else R.string.camera_edit_failed)
            }
        },
        onRemove = {
            scope.launch {
                // Leaving the screen cancels this scope, so the caller confirms the removal.
                if (repository.removeCamera(cameraId).isSuccess) onRemoved() else say(R.string.camera_edit_failed)
            }
        },
        video = { m, zoom, sharpen ->
            LiveVideo(repository, decoders, cameraId, true, m, zoomable = true, zoom = zoom, sharpen = sharpen)
        },
    )
}
