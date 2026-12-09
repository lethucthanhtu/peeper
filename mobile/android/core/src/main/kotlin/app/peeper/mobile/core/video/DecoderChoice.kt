package app.peeper.mobile.core.video

/**
 * Which kind of video decoder the phone should use. Persisted by [key]; an unknown or missing
 * key means [AUTO], so an older or damaged setting never blocks the picture.
 */
enum class DecoderMode(val key: String) {
    /** The phone's default decoder, which is hardware where the phone has one. Fallbacks are quiet. */
    AUTO("auto"),

    /** Hardware only; falls back to software with a visible reason. */
    HARDWARE("hardware"),

    /** A software-only decoder; falls back to hardware with a visible reason. */
    SOFTWARE("software"),
    ;

    companion object {
        fun fromKey(key: String?): DecoderMode = entries.firstOrNull { it.key == key } ?: AUTO
    }
}

/**
 * One decoder from `MediaCodecList`, reduced to what the choice needs. [hardwareAccelerated] and
 * [softwareOnly] come from `MediaCodecInfo` on Android 10 and later and are null before that.
 */
class CodecDescriptor(
    val name: String,
    val mimeTypes: List<String>,
    val hardwareAccelerated: Boolean? = null,
    val softwareOnly: Boolean? = null,
)

/** Why a decoder of another kind than the one asked for is used. */
enum class FallbackReason {
    /** Hardware was wanted and the phone has no hardware decoder for this video. */
    NO_HARDWARE,

    /** Hardware was wanted, the phone has one, but it did not start. */
    HARDWARE_FAILED,

    /** Software was wanted and the phone has no software decoder for this video. */
    NO_SOFTWARE,

    /** Software was wanted, the phone has one, but it did not start. */
    SOFTWARE_FAILED,
}

/**
 * A decoder to try, in order. [fallback] is why this is not the kind that was asked for, or null.
 * [warn] is true when the user chose a kind explicitly, so the fallback is worth showing as a
 * warning; under [DecoderMode.AUTO] a fallback is quiet.
 */
data class DecoderChoice(
    val name: String,
    val hardware: Boolean,
    val fallback: FallbackReason?,
    val warn: Boolean,
)

/**
 * Before Android 10 `MediaCodecInfo` has no hardware/software flags, so a decoder counts as
 * software only by these AOSP name prefixes. Limit: a vendor's own software decoder with another
 * name (for example `OMX.SEC.*.sw.dec` or `c2.vendor.*.sw`) is then taken as hardware, so on those
 * phones Hardware may start a software decoder and Software may find none and fall back. The
 * label still shows the real decoder name, so the user can tell.
 */
private val SOFTWARE_PREFIXES = listOf("c2.android.", "OMX.google.")

private fun CodecDescriptor.isSoftware(): Boolean =
    softwareOnly == true || hardwareAccelerated == false || SOFTWARE_PREFIXES.any { name.startsWith(it) }

/**
 * Orders the decoders to try for [mime]: the kind [mode] asks for first (in the phone's own
 * order, whose first entry is what `createDecoderByType` would give), then the other kind as the
 * fallback. The caller tries them in order and uses the first that configures; an empty list
 * means the phone has no decoder for [mime] at all.
 *
 * Secure (DRM) variants are skipped: a camera stream is never protected content.
 */
fun planDecoders(mode: DecoderMode, codecs: List<CodecDescriptor>, mime: String): List<DecoderChoice> {
    val usable = codecs
        .filter { c -> !c.name.endsWith(".secure") && c.mimeTypes.any { it.equals(mime, ignoreCase = true) } }
        .distinctBy { it.name }
    val (software, hardware) = usable.partition { it.isSoftware() }
    val warn = mode != DecoderMode.AUTO
    return if (mode == DecoderMode.SOFTWARE) {
        val reason = if (software.isEmpty()) FallbackReason.NO_SOFTWARE else FallbackReason.SOFTWARE_FAILED
        software.map { DecoderChoice(it.name, hardware = false, fallback = null, warn = false) } +
            hardware.map { DecoderChoice(it.name, hardware = true, fallback = reason, warn = true) }
    } else {
        val reason = if (hardware.isEmpty()) FallbackReason.NO_HARDWARE else FallbackReason.HARDWARE_FAILED
        hardware.map { DecoderChoice(it.name, hardware = true, fallback = null, warn = false) } +
            software.map { DecoderChoice(it.name, hardware = false, fallback = reason, warn = warn) }
    }
}

/**
 * The entries of [plan] after the decoder named [failed]: what to try when that decoder opened
 * but then failed on the stream. Empty when [failed] is the last entry or not in the plan.
 */
fun remainingAfter(plan: List<DecoderChoice>, failed: String): List<DecoderChoice> {
    val at = plan.indexOfFirst { it.name == failed }
    return if (at < 0) emptyList() else plan.drop(at + 1)
}

/**
 * What to try after the running decoder [failed] on the stream: the rest of [plan], but only
 * once per stream. Empty when this stream [alreadyRetried], when nothing was running, or when
 * [failed] was the last choice; the stream then ends with an error instead of looping.
 */
fun retryAfterFailure(
    plan: List<DecoderChoice>,
    failed: DecoderChoice?,
    alreadyRetried: Boolean,
): List<DecoderChoice> =
    if (alreadyRetried || failed == null) emptyList() else remainingAfter(plan, failed.name)

/**
 * [name] as a screen reader should say it: the dots, underscores and dashes of a codec name
 * become spaces, so "c2.qti.avc.decoder" is read as words and not as one run of punctuation.
 */
fun spokenName(name: String): String =
    name.split('.', '_', '-').filter { it.isNotEmpty() }.joinToString(" ")

/**
 * The one decoder to tell the user about when several streams run: a warning first, then any
 * fallback, then the first. Null when nothing is playing.
 */
fun summarize(active: List<DecoderChoice>): DecoderChoice? =
    active.firstOrNull { it.warn } ?: active.firstOrNull { it.fallback != null } ?: active.firstOrNull()
