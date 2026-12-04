package app.peeper.mobile.engine

import app.peeper.mobile.core.model.AccountUi
import app.peeper.mobile.core.model.CameraSource
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.EndReason
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.core.model.NotificationKind
import app.peeper.mobile.core.model.NotificationUi
import app.peeper.mobile.core.model.TileState
import uniffi.camdeck_mobile.CameraInfo
import uniffi.camdeck_mobile.CloudAccountInfo
import uniffi.camdeck_mobile.CloudBrand
import uniffi.camdeck_mobile.EngineException
import uniffi.camdeck_mobile.NotificationItem
import uniffi.camdeck_mobile.StreamEnd
import uniffi.camdeck_mobile.CameraSource as EngineSource
import uniffi.camdeck_mobile.NotificationKind as EngineKind
import uniffi.camdeck_mobile.TileState as EngineTile

/** The only place that knows both the engine's generated types and the UI models. */

fun EngineSource.toUi(): CameraSource = when (this) {
    EngineSource.LAN -> CameraSource.LAN
    EngineSource.EZVIZ -> CameraSource.EZVIZ
    EngineSource.IMOU -> CameraSource.IMOU
}

fun EngineTile.toUi(): TileState = when (this) {
    EngineTile.LIVE -> TileState.LIVE
    EngineTile.CONNECTING -> TileState.CONNECTING
    EngineTile.WAKING -> TileState.WAKING
    EngineTile.FAILED -> TileState.FAILED
    EngineTile.ALARM -> TileState.ALARM
    EngineTile.OFFLINE -> TileState.OFFLINE
    EngineTile.PAUSED -> TileState.PAUSED
}

fun EngineKind.toUi(): NotificationKind = when (this) {
    EngineKind.PERSON -> NotificationKind.PERSON
    EngineKind.MOTION -> NotificationKind.MOTION
    EngineKind.SOUND -> NotificationKind.SOUND
    EngineKind.LOW_BATTERY -> NotificationKind.LOW_BATTERY
    EngineKind.OFFLINE -> NotificationKind.OFFLINE
    EngineKind.OTHER -> NotificationKind.OTHER
}

fun CloudBrand.toUi(): CameraSource = when (this) {
    CloudBrand.EZVIZ -> CameraSource.EZVIZ
    CloudBrand.IMOU -> CameraSource.IMOU
}

fun StreamEnd.toUi(): EndReason = when (this) {
    StreamEnd.STOPPED -> EndReason.STOPPED
    StreamEnd.OFFLINE -> EndReason.OFFLINE
    StreamEnd.AUTH_FAILED -> EndReason.AUTH_FAILED
    StreamEnd.UNSUPPORTED -> EndReason.UNSUPPORTED
    StreamEnd.ERROR -> EndReason.ERROR
}

fun CameraInfo.toUi() = CameraUi(
    id = id,
    name = name,
    source = source.toUi(),
    model = model,
    state = state.toUi(),
    hasPtz = hasPtz,
    hasLive = hasLive,
)

fun NotificationItem.toUi() = NotificationUi(
    id = id,
    cameraId = cameraId,
    cameraName = cameraName,
    kind = kind.toUi(),
    at = at,
    read = read,
    hasPicture = picture != null,
)

fun CloudAccountInfo.toUi() = AccountUi(id = id, brand = brand.toUi(), label = label, cameras = cameras.toInt())

/** Failure of an engine call, reduced to a class the UI can word. Carries no engine detail. */
class EngineFailure(val kind: FailureKind) : Exception(kind.name)

fun Throwable.toFailure(): EngineFailure = this as? EngineFailure ?: EngineFailure(
    when (this) {
        is EngineException.InvalidInput -> FailureKind.INVALID_INPUT
        is EngineException.NotFound -> FailureKind.NOT_FOUND
        is EngineException.AuthFailed -> FailureKind.AUTH
        is EngineException.Unreachable -> FailureKind.UNREACHABLE
        is EngineException.Unsupported -> FailureKind.UNSUPPORTED
        else -> FailureKind.INTERNAL
    },
)
