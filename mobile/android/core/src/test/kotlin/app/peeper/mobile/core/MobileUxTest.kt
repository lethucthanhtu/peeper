package app.peeper.mobile.core

import app.peeper.mobile.core.model.CameraSource
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.core.model.GridBody
import app.peeper.mobile.core.model.LoadState
import app.peeper.mobile.core.model.MAX_CAMERA_NAME_CHARS
import app.peeper.mobile.core.model.NotOnMobile
import app.peeper.mobile.core.model.RenameError
import app.peeper.mobile.core.model.TileState
import app.peeper.mobile.core.model.gridBody
import app.peeper.mobile.core.model.notOnMobile
import app.peeper.mobile.core.model.validateCameraName
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class MobileUxTest {
    private fun camera(ptz: Boolean = false) = CameraUi("c1", "Porch", CameraSource.LAN, "M", TileState.LIVE, ptz, true)

    @Test
    fun beforeTheFirstRefreshTheGridShowsLoadingNotTheEmptyState() {
        assertEquals(GridBody.LOADING, gridBody(LoadState(), cameraCount = 0))
    }

    @Test
    fun anEmptyListAfterASuccessfulRefreshIsTheEmptyState() {
        assertEquals(GridBody.EMPTY, gridBody(LoadState().started().succeeded(), cameraCount = 0))
    }

    @Test
    fun aFailedFirstRefreshShowsTheFailureNotTheEmptyState() {
        val load = LoadState().started().failed(FailureKind.UNREACHABLE)
        assertEquals(GridBody.FAILED, gridBody(load, cameraCount = 0))
    }

    @Test
    fun camerasStayVisibleAndTheFailureBecomesABanner() {
        val load = LoadState().started().succeeded().started().failed(FailureKind.INTERNAL)
        assertEquals(GridBody.CAMERAS, gridBody(load, cameraCount = 2))
    }

    @Test
    fun aSuccessfulRefreshClearsTheError() {
        val load = LoadState().failed(FailureKind.AUTH).started().succeeded()
        assertNull(load.error)
        assertEquals(false, load.refreshing)
    }

    @Test
    fun startingARefreshKeepsTheLastErrorUntilItEnds() {
        val load = LoadState().failed(FailureKind.AUTH).started()
        assertEquals(true, load.refreshing)
        assertEquals(FailureKind.AUTH, load.error)
    }

    @Test
    fun cameraNamesFollowTheEngineRule() {
        assertNull(validateCameraName("  Porch  "))
        assertEquals(RenameError.REQUIRED, validateCameraName("   "))
        assertEquals(RenameError.TOO_LONG, validateCameraName("x".repeat(MAX_CAMERA_NAME_CHARS + 1)))
        assertNull(validateCameraName("x".repeat(MAX_CAMERA_NAME_CHARS)))
        assertEquals(RenameError.INVALID, validateCameraName("Porch\u0007"))
    }

    @Test
    fun presetsAreOnlySignpostedOnPtzCameras() {
        assertEquals(listOf(NotOnMobile.PLAYBACK, NotOnMobile.TALK), notOnMobile(camera(ptz = false)))
        assertEquals(listOf(NotOnMobile.PLAYBACK, NotOnMobile.PRESETS, NotOnMobile.TALK), notOnMobile(camera(ptz = true)))
    }
}
