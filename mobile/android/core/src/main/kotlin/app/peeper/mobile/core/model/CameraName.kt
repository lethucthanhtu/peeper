package app.peeper.mobile.core.model

/** The engine's limit on a camera name, in characters (`MAX_NAME_CHARS` in camdeck-mobile). */
const val MAX_CAMERA_NAME_CHARS = 100

/** Why a new camera name is refused. */
enum class RenameError { REQUIRED, TOO_LONG, INVALID }

/**
 * Checks a camera name the way the engine will, so the rename dialog can explain the problem
 * before calling it. Returns null when the trimmed name is fine.
 */
fun validateCameraName(name: String): RenameError? {
    val trimmed = name.trim()
    return when {
        trimmed.isEmpty() -> RenameError.REQUIRED
        trimmed.codePointCount(0, trimmed.length) > MAX_CAMERA_NAME_CHARS -> RenameError.TOO_LONG
        trimmed.any { it.isISOControl() } -> RenameError.INVALID
        else -> null
    }
}
