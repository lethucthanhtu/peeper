package app.peeper.mobile.core.model

/** Colour family of a tile state. The theme maps each tone to a colour; the word and icon carry the meaning too. */
enum class Tone { ONLINE, BUSY, DANGER, OFFLINE }

/** Icon of a tile state. The app maps each to a vector; names follow the desktop app's icon set. */
enum class TileIcon { VIDEO, REFRESH, MOON, WARNING, SIREN, CLOUD_OFF, MINUS }

/** Same table as the desktop `TileState::tone`. */
fun TileState.tone(): Tone = when (this) {
    TileState.LIVE -> Tone.ONLINE
    TileState.CONNECTING, TileState.WAKING -> Tone.BUSY
    TileState.FAILED, TileState.ALARM -> Tone.DANGER
    TileState.OFFLINE, TileState.PAUSED -> Tone.OFFLINE
}

/** Same table as the desktop `TileState::icon`. */
fun TileState.icon(): TileIcon = when (this) {
    TileState.LIVE -> TileIcon.VIDEO
    TileState.CONNECTING -> TileIcon.REFRESH
    TileState.WAKING -> TileIcon.MOON
    TileState.FAILED -> TileIcon.WARNING
    TileState.ALARM -> TileIcon.SIREN
    TileState.OFFLINE -> TileIcon.CLOUD_OFF
    TileState.PAUSED -> TileIcon.MINUS
}

fun TileState.labelKey(): StringKey = when (this) {
    TileState.LIVE -> StringKey.STATE_LIVE
    TileState.CONNECTING -> StringKey.STATE_CONNECTING
    TileState.WAKING -> StringKey.STATE_WAKING
    TileState.FAILED -> StringKey.STATE_FAILED
    TileState.ALARM -> StringKey.STATE_ALARM
    TileState.OFFLINE -> StringKey.STATE_OFFLINE
    TileState.PAUSED -> StringKey.STATE_PAUSED
}

/** The word shown next to the state dot. */
fun TileState.label(catalog: StringCatalog): String = catalog.get(labelKey())

/** A tile shows live video only in these states. */
fun TileState.showsVideo(): Boolean = this == TileState.LIVE || this == TileState.ALARM

fun NotificationKind.labelKey(): StringKey = when (this) {
    NotificationKind.PERSON -> StringKey.NOTIF_PERSON
    NotificationKind.MOTION -> StringKey.NOTIF_MOTION
    NotificationKind.SOUND -> StringKey.NOTIF_SOUND
    NotificationKind.LOW_BATTERY -> StringKey.NOTIF_LOW_BATTERY
    NotificationKind.OFFLINE -> StringKey.NOTIF_OFFLINE
    NotificationKind.OTHER -> StringKey.NOTIF_OTHER
}

/** The app asks the engine for a stream only while the camera is in one of these states. */
fun TileState.wantsStream(): Boolean = when (this) {
    TileState.LIVE, TileState.ALARM, TileState.CONNECTING, TileState.WAKING -> true
    TileState.FAILED, TileState.OFFLINE, TileState.PAUSED -> false
}
