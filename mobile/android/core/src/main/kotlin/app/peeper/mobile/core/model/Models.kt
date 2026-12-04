package app.peeper.mobile.core.model

/** Where a camera comes from. Mirrors the engine's `CameraSource`. */
enum class CameraSource { LAN, EZVIZ, IMOU }

/** Mirrors the desktop tile states and the engine's `TileState`. */
enum class TileState { LIVE, CONNECTING, WAKING, FAILED, ALARM, OFFLINE, PAUSED }

/** Mirrors the engine's `NotificationKind`. */
enum class NotificationKind { PERSON, MOTION, SOUND, LOW_BATTERY, OFFLINE, OTHER }

/** A camera as the screens see it. The app layer maps the engine's `CameraInfo` into this. */
data class CameraUi(
    val id: String,
    val name: String,
    val source: CameraSource,
    val model: String,
    val state: TileState,
    val hasPtz: Boolean,
    val hasLive: Boolean,
)

/** A notification as the screens see it. `at` is unix seconds. */
data class NotificationUi(
    val id: String,
    val cameraId: String,
    val cameraName: String,
    val kind: NotificationKind,
    val at: Long,
    val read: Boolean,
    val hasPicture: Boolean,
)

/** A cloud account as the settings screen sees it. [brand] is never [CameraSource.LAN]. */
data class AccountUi(
    val id: String,
    val brand: CameraSource,
    val label: String,
    val cameras: Int,
)


/** Why a live stream stopped on its own. Mirrors the engine's `StreamEnd`. */
enum class EndReason { STOPPED, OFFLINE, AUTH_FAILED, UNSUPPORTED, ERROR }

/** Class of failure the UI words for the user. Mirrors the engine's error codes. */
enum class FailureKind { INVALID_INPUT, NOT_FOUND, AUTH, UNREACHABLE, UNSUPPORTED, INTERNAL }


/** A camera found by the LAN scan. */
data class DiscoveredUi(val host: String, val onvifPort: Int, val name: String)

/** Result of a cloud sign-in step. */
sealed interface SignInOutcome {
    data class Done(val camerasAdded: Int) : SignInOutcome
    data class NeedsCode(val challengeId: String) : SignInOutcome
}
