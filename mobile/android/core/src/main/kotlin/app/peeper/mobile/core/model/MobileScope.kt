package app.peeper.mobile.core.model

/** Desktop features the phone app does not have yet (owner decision D12). */
enum class NotOnMobile { PLAYBACK, PRESETS, TALK }

/**
 * The missing features to signpost on [camera]'s screen, in the order they are listed.
 * Presets only matter on a camera that can move.
 */
fun notOnMobile(camera: CameraUi): List<NotOnMobile> = buildList {
    add(NotOnMobile.PLAYBACK)
    if (camera.hasPtz) add(NotOnMobile.PRESETS)
    add(NotOnMobile.TALK)
}
