package app.peeper.mobile.core

import app.peeper.mobile.core.model.SharpChip
import app.peeper.mobile.core.model.SharperZoomMode
import app.peeper.mobile.core.model.ZoomState
import app.peeper.mobile.core.model.sharpChip
import app.peeper.mobile.core.model.sharpPathAvailable
import app.peeper.mobile.core.model.sharpenActive
import app.peeper.mobile.core.model.zoomLabel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SharperZoomTest {
    @Test
    fun modeToggleFlipsAndStorageRoundTrips() {
        assertEquals(SharperZoomMode.OFF, SharperZoomMode.AUTO.toggled())
        assertEquals(SharperZoomMode.AUTO, SharperZoomMode.OFF.toggled())
        for (mode in SharperZoomMode.entries) {
            assertEquals(mode, SharperZoomMode.fromStorage(mode.storage))
        }
    }

    @Test
    fun unknownStoredValueFallsBackToAuto() {
        assertEquals(SharperZoomMode.AUTO, SharperZoomMode.fromStorage(null))
        assertEquals(SharperZoomMode.AUTO, SharperZoomMode.fromStorage("junk"))
    }

    @Test
    fun zoomedOnlyAboveOne() {
        assertFalse(ZoomState().isZoomed)
        assertFalse(ZoomState(scale = 1.0005f).isZoomed)
        assertTrue(ZoomState(scale = 1.01f).isZoomed)
    }

    @Test
    fun scaleIsClampedToOneThroughEight() {
        assertEquals(8f, ZoomState().zoomBy(100f, 0f, 0f).scale, 0f)
        assertEquals(1f, ZoomState(scale = 2f).zoomBy(0.01f, 0f, 0f).scale, 0f)
        assertEquals(1f, ZoomState().zoomBy(Float.NaN, 0f, 0f).scale, 0f)
    }

    @Test
    fun zoomKeepsThePointUnderTheFingerFixed() {
        // Focus at the right edge, 0.25 of the width right of centre.
        val z = ZoomState().zoomBy(2f, 0.25f, 0f)
        assertEquals(2f, z.scale, 1e-6f)
        // The point under the focus stays put: translation = f - (f - 0) * 2 = -0.25.
        assertEquals(-0.25f, z.panX, 1e-6f)
        assertEquals(0f, z.panY, 1e-6f)
    }

    @Test
    fun panIsClampedSoTheEdgesStayCovered() {
        val z = ZoomState(scale = 2f).panBy(10f, -10f)
        assertEquals(0.5f, z.panX, 1e-6f) // (scale - 1) / 2
        assertEquals(-0.5f, z.panY, 1e-6f)
    }

    @Test
    fun panIgnoredAtOneAndZoomOutRecentres() {
        assertEquals(ZoomState(), ZoomState().panBy(0.3f, 0.3f))
        val out = ZoomState(scale = 2f, panX = 0.5f, panY = 0.5f).zoomBy(0.5f, 0f, 0f)
        assertEquals(ZoomState(), out)
    }

    @Test
    fun resetGoesBackToOneAndCentre() {
        assertEquals(ZoomState(), ZoomState(scale = 4f, panX = 0.2f, panY = -0.1f).reset())
    }

    @Test
    fun sharpenHasHysteresisBetween120And125() {
        assertFalse(sharpenActive(wasActive = false, scale = 1.24f))
        assertTrue(sharpenActive(wasActive = false, scale = 1.25f))
        assertTrue(sharpenActive(wasActive = true, scale = 1.21f))
        assertFalse(sharpenActive(wasActive = true, scale = 1.20f))
        assertFalse(sharpenActive(wasActive = true, scale = 1f))
    }

    @Test
    fun sharpPathNeedsAndroid13() {
        assertFalse(sharpPathAvailable(32))
        assertTrue(sharpPathAvailable(33))
        assertTrue(sharpPathAvailable(35))
    }

    @Test
    fun chipOnlyPastTheThresholdAndAvailable() {
        // 1.1x is zoomed but below the sharpening threshold: no chip.
        assertNull(sharpChip(SharperZoomMode.AUTO, sharpenActive(false, 1.1f), available = true))
        val past = sharpenActive(false, 2f)
        assertNull(sharpChip(SharperZoomMode.AUTO, past, available = false))
        assertEquals(SharpChip.ON, sharpChip(SharperZoomMode.AUTO, past, available = true))
        assertEquals(SharpChip.OFF, sharpChip(SharperZoomMode.OFF, past, available = true))
    }

    @Test
    fun chipTapTogglesTheMode() {
        assertEquals(SharperZoomMode.OFF, SharpChip.ON.tapped())
        assertEquals(SharperZoomMode.AUTO, SharpChip.OFF.tapped())
    }

    @Test
    fun zoomLabelMatchesDesktopFormat() {
        assertEquals("1.0\u00D7", zoomLabel(1f))
        assertEquals("2.5\u00D7", zoomLabel(2.5f))
        assertEquals("8.0\u00D7", zoomLabel(40f))
    }
}
