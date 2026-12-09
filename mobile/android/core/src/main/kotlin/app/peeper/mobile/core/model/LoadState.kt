package app.peeper.mobile.core.model

/**
 * Where the camera list's refresh stands. [loaded] turns true once a refresh has ended, either
 * way, so the grid can tell "still loading" from "really empty". [error] is the last refresh's
 * failure and stays until a refresh succeeds.
 */
data class LoadState(
    val loaded: Boolean = false,
    val refreshing: Boolean = false,
    val error: FailureKind? = null,
) {
    /** A refresh began; the last error stays visible until it ends. */
    fun started(): LoadState = copy(refreshing = true)

    /** The refresh ended with a list. */
    fun succeeded(): LoadState = LoadState(loaded = true)

    /** The refresh ended with [kind]. */
    fun failed(kind: FailureKind): LoadState = LoadState(loaded = true, error = kind)
}

/** What the camera tab shows in place of its grid. */
enum class GridBody { LOADING, FAILED, EMPTY, CAMERAS }

/** Cameras win over every other state; with none, a failure is shown instead of "No cameras". */
fun gridBody(load: LoadState, cameraCount: Int): GridBody = when {
    cameraCount > 0 -> GridBody.CAMERAS
    load.error != null -> GridBody.FAILED
    !load.loaded -> GridBody.LOADING
    else -> GridBody.EMPTY
}
