package app.peeper.mobile.core.video

/** Codec of a live stream. A plain copy of the engine's `VideoCodec`. */
enum class Codec { H264, H265 }

/**
 * The codec-specific data a MediaCodec decoder is configured with.
 * [csd0] is always present; [csd1] only for H.264 (PPS).
 */
class Csd(val csd0: ByteArray, val csd1: ByteArray?)

private val START_CODE = byteArrayOf(0, 0, 0, 1)

/**
 * Builds the `csd-0` / `csd-1` buffers from the engine's raw parameter sets (no start codes).
 *
 * - H.264 takes `[SPS, PPS]`: csd-0 = SPS, csd-1 = PPS.
 * - H.265 takes `[VPS, SPS, PPS]`: everything goes into csd-0, in that order.
 *
 * Returns null when the sets are incomplete, so the caller can end the stream as unsupported.
 */
fun buildCsd(codec: Codec, parameterSets: List<ByteArray>): Csd? {
    if (parameterSets.any { it.isEmpty() }) return null
    return when (codec) {
        Codec.H264 -> {
            if (parameterSets.size < 2) return null
            Csd(annexB(parameterSets[0]), annexB(parameterSets[1]))
        }
        Codec.H265 -> {
            if (parameterSets.size < 3) return null
            Csd(parameterSets.take(3).fold(ByteArray(0)) { acc, nal -> acc + annexB(nal) }, null)
        }
    }
}

private fun annexB(nal: ByteArray): ByteArray = START_CODE + nal
