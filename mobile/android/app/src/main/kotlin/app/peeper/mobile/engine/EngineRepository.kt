package app.peeper.mobile.engine

import android.content.Context
import app.peeper.mobile.core.model.AccountUi
import app.peeper.mobile.core.model.CameraSource
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.DiscoveredUi
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.core.model.LanForm
import app.peeper.mobile.core.model.LoadState
import app.peeper.mobile.core.model.NotificationUi
import app.peeper.mobile.core.model.SignInOutcome
import app.peeper.mobile.core.model.onvifPortNumber
import app.peeper.mobile.core.model.rtspPortNumber
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.camdeck_mobile.CloudBrand
import uniffi.camdeck_mobile.CloudSignInInput
import uniffi.camdeck_mobile.CloudSignInResult
import uniffi.camdeck_mobile.Engine
import uniffi.camdeck_mobile.EngineListener
import uniffi.camdeck_mobile.LanCameraInput
import uniffi.camdeck_mobile.LiveQuality
import uniffi.camdeck_mobile.LiveStream
import uniffi.camdeck_mobile.NotificationItem
import uniffi.camdeck_mobile.VideoSink
import java.util.concurrent.ConcurrentHashMap
import uniffi.camdeck_mobile.TileState as EngineTile

/**
 * The one owner of the engine. Screens read the [StateFlow]s and call the suspend functions;
 * nothing else in the app touches the generated bindings except the video sink.
 *
 * Threading: every engine call runs on [Dispatchers.IO] (the calls block on the network).
 * Listener callbacks arrive on engine threads, so they only update state or launch work; they
 * never call back into the engine on the same stack.
 */
class EngineRepository(context: Context, private val scope: CoroutineScope) : EngineListener {
    private val appContext = context.applicationContext

    private val _cameras = MutableStateFlow<List<CameraUi>>(emptyList())
    val cameras: StateFlow<List<CameraUi>> = _cameras.asStateFlow()

    private val _notifications = MutableStateFlow<List<NotificationUi>>(emptyList())
    val notifications: StateFlow<List<NotificationUi>> = _notifications.asStateFlow()

    private val _accounts = MutableStateFlow<List<AccountUi>>(emptyList())
    val accounts: StateFlow<List<AccountUi>> = _accounts.asStateFlow()

    private val _load = MutableStateFlow(LoadState())

    /** Whether the camera list has loaded yet, is refreshing, or failed (UX-64). */
    val load: StateFlow<LoadState> = _load.asStateFlow()

    private val _engineVersion = MutableStateFlow("")
    val engineVersion: StateFlow<String> = _engineVersion.asStateFlow()

    /** JPEG thumbnails of the notifications currently in the list. */
    private val pictures = ConcurrentHashMap<String, ByteArray>()

    /** PTZ commands go through one lane so a stop can never overtake the move before it. */
    private val ptzDispatcher = Dispatchers.IO.limitedParallelism(1)

    private val engine: Deferred<Engine> = scope.async(Dispatchers.IO, start = CoroutineStart.LAZY) {
        Engine(appContext.filesDir.absolutePath, KeystoreVault(appContext)).also { it.setListener(this@EngineRepository) }
    }

    private val cameraRefresh = CoalescingRefresh { performCameraRefresh() }

    // Runs the engine call on the IO dispatcher and reduces any failure to an [EngineFailure].
    private suspend fun <T> call(
        dispatcher: kotlinx.coroutines.CoroutineDispatcher = Dispatchers.IO,
        block: (Engine) -> T,
    ): Result<T> = withContext(dispatcher) {
        try {
            Result.success(block(engine.await()))
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            Result.failure(e.toFailure())
        }
    }

    // Engine callbacks (engine threads).

    override fun onCamerasChanged() {
        scope.launch { refreshCameras() }
    }

    override fun onTileState(cameraId: String, state: EngineTile, detail: String?) {
        val ui = state.toUi()
        _cameras.update { list -> list.map { if (it.id == cameraId) it.copy(state = ui) else it } }
    }

    override fun onNotification(item: NotificationItem) {
        item.picture?.let { pictures[item.id] = it }
        _notifications.update { list -> listOf(item.toUi()) + list.filterNot { it.id == item.id } }
    }

    // State.

    /** Loads everything the tabs show. The app calls it each time it comes to the foreground. */
    suspend fun refresh() {
        refreshCameras()
        refreshNotifications()
        call { it.version() }.onSuccess { _engineVersion.value = it }
    }

    /** Reloads the camera list only; the pull-to-refresh and Retry buttons call this. */
    suspend fun refreshCameras() = cameraRefresh.run()

    private suspend fun performCameraRefresh() {
        _load.update { it.started() }
        call { it.cameras() to it.cloudAccounts() }
            .onSuccess { (cameras, accounts) ->
                _cameras.value = cameras.map { it.toUi() }
                _accounts.value = accounts.map { it.toUi() }
                _load.update { it.succeeded() }
            }
            .onFailure { e -> _load.update { it.failed((e as EngineFailure).kind) } }
    }

    private suspend fun refreshNotifications() {
        call { it.notifications() }.onSuccess { items ->
            pictures.clear()
            items.forEach { item -> item.picture?.let { pictures[item.id] = it } }
            _notifications.value = items.map { it.toUi() }
        }
    }

    fun picture(notificationId: String): ByteArray? = pictures[notificationId]

    suspend fun markAllRead() {
        _notifications.update { list -> list.map { it.copy(read = true) } }
        call { it.markNotificationsRead() }
    }

    // Cameras and accounts.

    suspend fun addLanCamera(form: LanForm): Result<Unit> = call {
        it.addLanCamera(
            LanCameraInput(
                name = form.name.trim(),
                host = form.host.trim(),
                rtspPort = form.rtspPortNumber().toUShort(),
                onvifPort = form.onvifPortNumber().toUShort(),
                username = form.username.trim().ifEmpty { null },
                password = form.password.ifEmpty { null },
                mainPath = form.mainPath.trim().ifEmpty { null },
                subPath = form.subPath.trim().ifEmpty { null },
            ),
        )
    }.mapCatching { refreshCameras() }

    suspend fun discover(): Result<List<DiscoveredUi>> = call {
        appContext.withMulticastLock {
            it.discoverLan(DISCOVERY_TIMEOUT_MS.toUInt()).map { found ->
                DiscoveredUi(found.host, found.onvifPort.toInt(), found.name)
            }
        }
    }

    suspend fun signIn(brand: CameraSource, account: String, secret: String, region: String): Result<SignInOutcome> =
        call {
            it.signInCloud(
                CloudSignInInput(
                    brand = if (brand == CameraSource.IMOU) CloudBrand.IMOU else CloudBrand.EZVIZ,
                    account = account.trim(),
                    secret = secret,
                    region = region.trim(),
                ),
            )
        }.mapCatching { finishSignIn(it) }

    suspend fun submitCode(challengeId: String, code: String): Result<SignInOutcome> =
        call { it.submitCloudCode(challengeId, code.trim()) }.mapCatching { finishSignIn(it) }

    private suspend fun finishSignIn(result: CloudSignInResult): SignInOutcome = when (result) {
        is CloudSignInResult.Done -> {
            refreshCameras()
            SignInOutcome.Done(result.camerasAdded.toInt())
        }
        is CloudSignInResult.NeedsCode -> SignInOutcome.NeedsCode(result.challengeId)
    }

    suspend fun removeAccount(accountId: String): Result<Unit> =
        call { it.removeCloudAccount(accountId) }.mapCatching { refreshCameras() }

    /** Renames a camera. The engine trims the name and rejects an empty or over-long one. */
    suspend fun renameCamera(cameraId: String, name: String): Result<Unit> =
        call { it.renameCamera(cameraId, name) }.mapCatching { refreshCameras() }

    /** Removes a camera from this phone. Cloud cameras come back on the next sign-in. */
    suspend fun removeCamera(cameraId: String): Result<Unit> =
        call { it.removeCamera(cameraId) }.mapCatching { refreshCameras() }

    // Single camera.

    suspend fun snapshot(cameraId: String): Result<ByteArray> = call { it.snapshot(cameraId) }

    /** Fire and forget: a failed PTZ command is not worth interrupting the user for. */
    fun ptzMove(cameraId: String, pan: Float, tilt: Float, zoom: Float) {
        scope.launch { call(ptzDispatcher) { it.ptzMove(cameraId, pan, tilt, zoom) } }
    }

    fun ptzStop(cameraId: String) {
        scope.launch { call(ptzDispatcher) { it.ptzStop(cameraId) } }
    }

    // Live video.

    /**
     * Starts a stream on the IO dispatcher and returns at once. [onFailed] is called when the
     * engine refuses to start it. Stop the returned session when the picture leaves the screen.
     */
    fun openLive(cameraId: String, main: Boolean, sink: VideoSink, onFailed: (FailureKind) -> Unit): LiveSession {
        val session = LiveSession(scope)
        scope.launch {
            val quality = if (main) LiveQuality.MAIN else LiveQuality.SUB
            call { it.startLive(cameraId, quality, sink) }
                .onSuccess { session.attach(it) }
                .onFailure { onFailed((it as EngineFailure).kind) }
        }
        return session
    }

    private companion object {
        const val DISCOVERY_TIMEOUT_MS = 3_000
    }
}

/** A running (or starting) live stream. [stop] is safe from any thread, before or after the stream is attached. */
class LiveSession internal constructor(private val scope: CoroutineScope) {
    private var stream: LiveStream? = null
    private var stopped = false

    @Synchronized
    internal fun attach(s: LiveStream) {
        if (stopped) {
            scope.launch(Dispatchers.IO) { s.stop() }
        } else {
            stream = s
        }
    }

    @Synchronized
    fun stop() {
        if (stopped) return
        stopped = true
        val s = stream ?: return
        stream = null
        // Stopping can wait for the engine's network threads, so it never runs on the caller's thread.
        scope.launch(Dispatchers.IO) { s.stop() }
    }
}
