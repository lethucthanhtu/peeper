package app.peeper.mobile.engine

import app.peeper.mobile.core.model.CameraSource
import app.peeper.mobile.core.model.EndReason
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.core.model.NotificationKind
import app.peeper.mobile.core.model.TileState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import uniffi.camdeck_mobile.CameraInfo
import uniffi.camdeck_mobile.CloudAccountInfo
import uniffi.camdeck_mobile.CloudBrand
import uniffi.camdeck_mobile.EngineException
import uniffi.camdeck_mobile.NotificationItem
import uniffi.camdeck_mobile.StreamEnd
import org.junit.Test
import uniffi.camdeck_mobile.CameraSource as EngineSource
import uniffi.camdeck_mobile.NotificationKind as EngineKind
import uniffi.camdeck_mobile.TileState as EngineTile

class MappersTest {
    @Test
    fun everyEngineEnumValueHasAUiCounterpartWithTheSameName() {
        EngineSource.entries.forEach { assertEquals(it.name, it.toUi().name) }
        EngineTile.entries.forEach { assertEquals(it.name, it.toUi().name) }
        EngineKind.entries.forEach { assertEquals(it.name, it.toUi().name) }
        CloudBrand.entries.forEach { assertEquals(it.name, it.toUi().name) }
        StreamEnd.entries.forEach { assertEquals(it.name, it.toUi().name) }
    }

    @Test
    fun cameraInfoKeepsItsFields() {
        val ui = CameraInfo("c1", "Porch", EngineSource.EZVIZ, "EZVIZ H8c", EngineTile.WAKING, true, false).toUi()
        assertEquals("c1", ui.id)
        assertEquals("Porch", ui.name)
        assertEquals(CameraSource.EZVIZ, ui.source)
        assertEquals("EZVIZ H8c", ui.model)
        assertEquals(TileState.WAKING, ui.state)
        assertTrue(ui.hasPtz)
        assertFalse(ui.hasLive)
    }

    @Test
    fun notificationHasPictureOnlyWhenTheEngineSentBytes() {
        val withPicture = NotificationItem("n1", "c1", "Porch", EngineKind.PERSON, 100L, false, byteArrayOf(1))
        val without = withPicture.copy(picture = null)
        assertTrue(withPicture.toUi().hasPicture)
        assertFalse(without.toUi().hasPicture)
        assertEquals(NotificationKind.PERSON, withPicture.toUi().kind)
        assertEquals(100L, withPicture.toUi().at)
    }

    @Test
    fun accountCameraCountIsWidenedFromUnsigned() {
        val ui = CloudAccountInfo("a1", CloudBrand.IMOU, "me", 3u).toUi()
        assertEquals(CameraSource.IMOU, ui.brand)
        assertEquals(3, ui.cameras)
    }

    @Test
    fun streamEndReasonsMap() {
        assertEquals(EndReason.AUTH_FAILED, StreamEnd.AUTH_FAILED.toUi())
    }

    @Test
    fun engineErrorsBecomeFailureKindsWithoutKeepingDetail() {
        assertEquals(FailureKind.INVALID_INPUT, EngineException.InvalidInput("host").toFailure().kind)
        assertEquals(FailureKind.NOT_FOUND, EngineException.NotFound().toFailure().kind)
        assertEquals(FailureKind.AUTH, EngineException.AuthFailed().toFailure().kind)
        assertEquals(FailureKind.UNREACHABLE, EngineException.Unreachable().toFailure().kind)
        assertEquals(FailureKind.UNSUPPORTED, EngineException.Unsupported().toFailure().kind)
        assertEquals(FailureKind.INTERNAL, EngineException.Internal("secret detail").toFailure().kind)
        assertEquals(FailureKind.INTERNAL, IllegalStateException("x").toFailure().kind)
        assertEquals("INTERNAL", EngineException.Internal("secret detail").toFailure().message)
    }

    @Test
    fun anEngineFailureIsReturnedAsIs() {
        val failure = EngineFailure(FailureKind.AUTH)
        assertEquals(failure, failure.toFailure())
    }
}
