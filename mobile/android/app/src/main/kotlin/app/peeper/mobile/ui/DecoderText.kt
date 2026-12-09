package app.peeper.mobile.ui

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import app.peeper.mobile.R
import app.peeper.mobile.core.video.DecoderChoice
import app.peeper.mobile.core.video.FallbackReason
import app.peeper.mobile.core.video.spokenName

/**
 * "Hardware (c2.qti.avc.decoder)", plus the reason when it is not what was asked for. [spoken]
 * gives the screen-reader form, with the codec name as words (see [spokenName]).
 */
@Composable
fun DecoderChoice.describe(spoken: Boolean = false): String {
    val shownName = if (spoken) spokenName(name) else name
    return withReason(stringResource(if (hardware) R.string.decoder_hw else R.string.decoder_sw, shownName))
}

/**
 * The everyday form: "Hardware" or "Software", plus the reason when it is not what was asked
 * for. The codec name is left for a smaller line under it (UX-59: plain words first).
 */
@Composable
fun DecoderChoice.plainWords(): String =
    withReason(stringResource(if (hardware) R.string.decoder_hardware else R.string.decoder_software))

/** [what], followed by why the choice is not the one asked for, if it is not. */
@Composable
private fun DecoderChoice.withReason(what: String): String {
    val why = fallback?.let { stringResource(it.textRes()) } ?: return what
    return stringResource(R.string.decoder_with_reason, what, why)
}

private fun FallbackReason.textRes(): Int = when (this) {
    FallbackReason.NO_HARDWARE -> R.string.decoder_why_no_hardware
    FallbackReason.HARDWARE_FAILED -> R.string.decoder_why_hardware_failed
    FallbackReason.NO_SOFTWARE -> R.string.decoder_why_no_software
    FallbackReason.SOFTWARE_FAILED -> R.string.decoder_why_software_failed
}
