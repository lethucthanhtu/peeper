package app.peeper.mobile.core

import app.peeper.mobile.core.video.CodecDescriptor
import app.peeper.mobile.core.video.DecoderChoice
import app.peeper.mobile.core.video.DecoderMode
import app.peeper.mobile.core.video.FallbackReason
import app.peeper.mobile.core.video.planDecoders
import app.peeper.mobile.core.video.remainingAfter
import app.peeper.mobile.core.video.retryAfterFailure
import app.peeper.mobile.core.video.spokenName
import app.peeper.mobile.core.video.summarize
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DecoderChoiceTest {
    private val avc = "video/avc"
    private val hevc = "video/hevc"

    private fun codec(
        name: String,
        mime: String = avc,
        hardware: Boolean? = null,
        softwareOnly: Boolean? = null,
    ) = CodecDescriptor(name, listOf(mime), hardware, softwareOnly)

    private val phone = listOf(
        codec("c2.qti.avc.decoder", hardware = true, softwareOnly = false),
        codec("c2.qti.avc.decoder.secure", hardware = true, softwareOnly = false),
        codec("c2.android.avc.decoder", hardware = false, softwareOnly = true),
        codec("c2.qti.hevc.decoder", hevc, hardware = true, softwareOnly = false),
    )

    @Test
    fun autoTakesTheFirstHardwareDecoderForTheMimeType() {
        val plan = planDecoders(DecoderMode.AUTO, phone, avc)
        assertEquals(DecoderChoice("c2.qti.avc.decoder", hardware = true, fallback = null, warn = false), plan.first())
    }

    @Test
    fun hardwareTakesTheFirstHardwareDecoderForTheMimeType() {
        val plan = planDecoders(DecoderMode.HARDWARE, phone, avc)
        assertEquals("c2.qti.avc.decoder", plan.first().name)
        assertTrue(plan.first().hardware)
        assertNull(plan.first().fallback)
    }

    @Test
    fun secureVariantsAreNeverChosen() {
        val plan = planDecoders(DecoderMode.AUTO, phone, avc)
        assertFalse(plan.any { it.name.endsWith(".secure") })
    }

    @Test
    fun mimeTypeMatchingIgnoresCase() {
        val plan = planDecoders(DecoderMode.AUTO, listOf(codec("hw", "VIDEO/AVC", hardware = true)), avc)
        assertEquals("hw", plan.first().name)
    }

    @Test
    fun anotherMimeTypeDoesNotMatch() {
        val plan = planDecoders(DecoderMode.AUTO, phone, hevc)
        assertEquals(listOf("c2.qti.hevc.decoder"), plan.map { it.name })
    }

    @Test
    fun softwareTakesTheSoftwareOnlyDecoder() {
        val plan = planDecoders(DecoderMode.SOFTWARE, phone, avc)
        assertEquals(DecoderChoice("c2.android.avc.decoder", hardware = false, fallback = null, warn = false), plan.first())
    }

    @Test
    fun softwareRecognisesGoogleNamesWithoutAnyFlag() {
        val old = listOf(codec("OMX.qcom.video.decoder.avc"), codec("OMX.google.h264.decoder"))
        assertEquals("OMX.google.h264.decoder", planDecoders(DecoderMode.SOFTWARE, old, avc).first().name)
        val c2 = listOf(codec("c2.mtk.avc.decoder"), codec("c2.android.avc.decoder"))
        assertEquals("c2.android.avc.decoder", planDecoders(DecoderMode.SOFTWARE, c2, avc).first().name)
    }

    @Test
    fun softwareOnlyFlagWinsOverTheName() {
        val list = listOf(codec("hw.avc"), codec("vendor.sw.avc", softwareOnly = true))
        assertEquals("vendor.sw.avc", planDecoders(DecoderMode.SOFTWARE, list, avc).first().name)
        assertFalse(planDecoders(DecoderMode.AUTO, list, avc).first().name == "vendor.sw.avc")
    }

    @Test
    fun aDecoderThatIsNotHardwareAcceleratedCountsAsSoftware() {
        val list = listOf(codec("vendor.slow.avc", hardware = false), codec("vendor.fast.avc", hardware = true))
        assertEquals("vendor.fast.avc", planDecoders(DecoderMode.AUTO, list, avc).first().name)
        assertEquals("vendor.slow.avc", planDecoders(DecoderMode.SOFTWARE, list, avc).first().name)
    }

    @Test
    fun hardwareFallsBackToSoftwareWithAWarningWhenThePhoneHasNone() {
        val list = listOf(codec("c2.android.avc.decoder", softwareOnly = true))
        val first = planDecoders(DecoderMode.HARDWARE, list, avc).first()
        assertEquals(DecoderChoice("c2.android.avc.decoder", hardware = false, FallbackReason.NO_HARDWARE, warn = true), first)
    }

    @Test
    fun autoFallsBackToSoftwareQuietlyWhenThePhoneHasNoHardware() {
        val list = listOf(codec("c2.android.avc.decoder", softwareOnly = true))
        val first = planDecoders(DecoderMode.AUTO, list, avc).first()
        assertEquals(DecoderChoice("c2.android.avc.decoder", hardware = false, FallbackReason.NO_HARDWARE, warn = false), first)
    }

    @Test
    fun hardwareListsSoftwareAfterItAsTheFallbackWhenHardwareFailsToConfigure() {
        val plan = planDecoders(DecoderMode.HARDWARE, phone, avc)
        assertEquals(listOf("c2.qti.avc.decoder", "c2.android.avc.decoder"), plan.map { it.name })
        assertEquals(DecoderChoice("c2.android.avc.decoder", hardware = false, FallbackReason.HARDWARE_FAILED, warn = true), plan[1])
    }

    @Test
    fun autoFallbackAfterAFailedConfigureIsQuiet() {
        val plan = planDecoders(DecoderMode.AUTO, phone, avc)
        assertEquals(FallbackReason.HARDWARE_FAILED, plan[1].fallback)
        assertFalse(plan[1].warn)
    }

    @Test
    fun everyHardwareDecoderIsTriedBeforeSoftware() {
        val list = listOf(codec("hw.a", hardware = true), codec("hw.b", hardware = true), codec("c2.android.avc.decoder"))
        assertEquals(listOf("hw.a", "hw.b", "c2.android.avc.decoder"), planDecoders(DecoderMode.AUTO, list, avc).map { it.name })
    }

    @Test
    fun softwareFallsBackToHardwareWithAWarningWhenThereIsNoSoftwareDecoder() {
        val list = listOf(codec("c2.qti.avc.decoder", hardware = true))
        val first = planDecoders(DecoderMode.SOFTWARE, list, avc).first()
        assertEquals(DecoderChoice("c2.qti.avc.decoder", hardware = true, FallbackReason.NO_SOFTWARE, warn = true), first)
    }

    @Test
    fun softwareListsHardwareAfterItWhenSoftwareFailsToConfigure() {
        val plan = planDecoders(DecoderMode.SOFTWARE, phone, avc)
        assertEquals(listOf("c2.android.avc.decoder", "c2.qti.avc.decoder"), plan.map { it.name })
        assertEquals(FallbackReason.SOFTWARE_FAILED, plan[1].fallback)
    }

    @Test
    fun noDecoderForTheMimeTypeGivesAnEmptyPlan() {
        assertTrue(planDecoders(DecoderMode.AUTO, phone, "video/av01").isEmpty())
        assertTrue(planDecoders(DecoderMode.SOFTWARE, emptyList(), avc).isEmpty())
    }

    @Test
    fun theSameNameIsNeverPlannedTwice() {
        val list = listOf(codec("hw.a", hardware = true), codec("hw.a", hardware = true))
        assertEquals(1, planDecoders(DecoderMode.AUTO, list, avc).size)
    }

    @Test
    fun modeKeysRoundTripAndUnknownKeysMeanAuto() {
        for (mode in DecoderMode.entries) assertEquals(mode, DecoderMode.fromKey(mode.key))
        assertEquals(DecoderMode.AUTO, DecoderMode.fromKey(null))
        assertEquals(DecoderMode.AUTO, DecoderMode.fromKey("gpu"))
    }

    @Test
    fun summaryOfNothingIsNull() {
        assertNull(summarize(emptyList()))
    }

    @Test
    fun summaryPrefersAWarningThenAnyFallbackThenTheFirst() {
        val plain = DecoderChoice("a", hardware = true, fallback = null, warn = false)
        val quiet = DecoderChoice("b", hardware = false, FallbackReason.NO_HARDWARE, warn = false)
        val warned = DecoderChoice("c", hardware = false, FallbackReason.HARDWARE_FAILED, warn = true)
        assertEquals(plain, summarize(listOf(plain, plain)))
        assertEquals(quiet, summarize(listOf(plain, quiet)))
        assertEquals(warned, summarize(listOf(plain, quiet, warned)))
    }

    @Test
    fun aDecoderThatFailsOnTheStreamLeavesTheRestOfThePlan() {
        val plan = planDecoders(DecoderMode.HARDWARE, phone, avc)
        val rest = remainingAfter(plan, "c2.qti.avc.decoder")
        assertEquals(listOf("c2.android.avc.decoder"), rest.map { it.name })
        assertEquals(FallbackReason.HARDWARE_FAILED, rest.first().fallback)
        assertTrue(remainingAfter(plan, "c2.android.avc.decoder").isEmpty())
        assertTrue(remainingAfter(plan, "not.in.plan").isEmpty())
    }

    @Test
    fun aStreamMovesOnOnceAfterADecoderFailsMidStream() {
        val plan = planDecoders(DecoderMode.AUTO, phone, avc)
        val hardware = plan.first()
        assertTrue(hardware.hardware)

        // First failure: the rest of the plan, starting with the software decoder.
        val rest = retryAfterFailure(plan, hardware, alreadyRetried = false)
        assertEquals(listOf("c2.android.avc.decoder"), rest.map { it.name })

        // The fallback fails too: no second retry, the stream ends.
        assertTrue(retryAfterFailure(plan, rest.first(), alreadyRetried = true).isEmpty())
        // Even a failure of the first entry is not retried twice in one stream.
        assertTrue(retryAfterFailure(plan, hardware, alreadyRetried = true).isEmpty())
        // Nothing was running, or the last choice failed: nothing left to try.
        assertTrue(retryAfterFailure(plan, null, alreadyRetried = false).isEmpty())
        assertTrue(retryAfterFailure(plan, plan.last(), alreadyRetried = false).isEmpty())
    }

    @Test
    fun aCodecNameIsSpokenAsWords() {
        assertEquals("c2 qti avc decoder", spokenName("c2.qti.avc.decoder"))
        assertEquals("OMX google h264 decoder", spokenName("OMX.google.h264.decoder"))
        assertEquals("c2 exynos hevc decoder", spokenName("c2.exynos_hevc-decoder"))
        assertEquals("", spokenName(""))
    }
}
