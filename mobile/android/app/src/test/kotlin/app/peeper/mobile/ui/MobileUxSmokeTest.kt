package app.peeper.mobile.ui

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.FailureKind
import app.peeper.mobile.core.model.LoadState
import app.peeper.mobile.core.model.NotificationFilter
import app.peeper.mobile.core.model.NotificationUi
import app.peeper.mobile.core.model.SourceFilter
import app.peeper.mobile.ui.screens.CameraGridScreen
import app.peeper.mobile.ui.screens.NotificationsScreen
import app.peeper.mobile.ui.screens.SingleCameraScreen
import app.peeper.mobile.ui.theme.PeeperTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Compose smoke tests for the mobile UX audit (UX-68): each screen state the audit asked for
 * renders and its main action reaches the caller. Invented data only, English resources.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "en")
class MobileUxSmokeTest {
    @get:Rule
    val compose = createComposeRule()

    private fun grid(load: LoadState, cameras: List<CameraUi> = emptyList(), onRefresh: () -> Unit = {}) {
        compose.setContent {
            PeeperTheme {
                CameraGridScreen(
                    cameras = cameras,
                    catalog = rememberCatalog(),
                    selected = SourceFilter.ALL,
                    onSelect = {},
                    onOpen = {},
                    onAdd = {},
                    load = load,
                    onRefresh = onRefresh,
                )
            }
        }
    }

    @Test
    fun gridShowsLoadingBeforeTheFirstRefreshEnds() {
        grid(LoadState())
        compose.onNodeWithContentDescription("Loading cameras").assertIsDisplayed()
    }

    @Test
    fun gridShowsAFailureWithRetryInsteadOfAnEmptyList() {
        var refreshes = 0
        grid(LoadState().failed(FailureKind.UNREACHABLE), onRefresh = { refreshes++ })
        compose.onNodeWithText("Couldn't load your cameras").assertIsDisplayed()
        compose.onNodeWithText("Try again").performClick()
        assertEquals(1, refreshes)
    }

    @Test
    fun gridShowsTheEmptyStateOnlyAfterALoad() {
        grid(LoadState(loaded = true))
        compose.onNodeWithText("Loading cameras").assertDoesNotExist()
        compose.onNodeWithContentDescription("Loading cameras").assertDoesNotExist()
    }

    private fun camera(
        fullscreen: Boolean = false,
        onFullscreen: (Boolean) -> Unit = {},
        onRename: (String) -> Unit = {},
        onRemove: () -> Unit = {},
        camera: CameraUi? = FakeData.cameras.first(),
    ) {
        compose.setContent {
            PeeperTheme {
                SingleCameraScreen(
                    camera = camera,
                    catalog = rememberCatalog(),
                    onBack = {},
                    onSnapshot = {},
                    snapshotBusy = false,
                    onPtzMove = { _, _, _ -> },
                    onPtzStop = {},
                    fullscreen = fullscreen,
                    onFullscreenChange = onFullscreen,
                    onRename = onRename,
                    onRemove = onRemove,
                )
            }
        }
    }

    @Test
    fun cameraScreenSignpostsWhatIsNotOnMobileYet() {
        camera()
        compose.onNodeWithText("Not on mobile yet").assertExists()
        compose.onNodeWithText("• Presets").assertExists()
    }

    @Test
    fun fullscreenButtonAsksToEnterAndExit() {
        val asked = mutableListOf<Boolean>()
        camera(onFullscreen = { asked += it })
        compose.onNodeWithContentDescription("Full screen").performClick()
        assertEquals(listOf(true), asked)
    }

    @Test
    fun fullscreenHidesTheMenuAndOffersExit() {
        val asked = mutableListOf<Boolean>()
        camera(fullscreen = true, onFullscreen = { asked += it })
        compose.onNodeWithTag("camera_menu").assertDoesNotExist()
        compose.onNodeWithContentDescription("Exit full screen").performClick()
        assertEquals(listOf(false), asked)
    }

    @Test
    fun renameChecksTheNameBeforeSaving() {
        val names = mutableListOf<String>()
        camera(onRename = { names += it })
        compose.onNodeWithTag("camera_menu").performClick()
        compose.onNodeWithText("Rename").performClick()
        compose.onNodeWithText("Save").assertIsNotEnabled()
        compose.onNode(hasSetTextAction()).performTextReplacement("  ")
        compose.onNodeWithText("Enter a name").assertExists()
        compose.onNode(hasSetTextAction()).performTextReplacement("Front gate")
        compose.onNodeWithText("Save").assertIsEnabled().performClick()
        assertEquals(listOf("Front gate"), names)
    }

    @Test
    fun removeAsksFirstAndNamesTheCamera() {
        var removed = 0
        camera(onRemove = { removed++ })
        compose.onNodeWithTag("camera_menu").performClick()
        compose.onNodeWithText("Remove camera").performClick()
        compose.onNodeWithText("Remove ${FakeData.cameras.first().name}?").assertIsDisplayed()
        assertEquals(0, removed)
        compose.onNodeWithText("Remove").performClick()
        assertEquals(1, removed)
    }

    @Test
    fun aMissingCameraSaysSoInsteadOfABlankScreen() {
        camera(camera = null)
        compose.onNodeWithText("This camera is gone").assertIsDisplayed()
        compose.onNodeWithText("Back to cameras").assertIsDisplayed()
    }

    @Test
    fun notificationsSayAlertsNeedTheAppOpenAndOpenTheCamera() {
        val opened = mutableListOf<NotificationUi>()
        compose.setContent {
            PeeperTheme {
                NotificationsScreen(
                    items = FakeData.notifications,
                    catalog = rememberCatalog(),
                    nowSec = FakeData.NOW,
                    selected = NotificationFilter.ALL,
                    onSelect = {},
                    onMarkAllRead = {},
                    picture = { null },
                    onOpen = { opened += it },
                )
            }
        }
        compose.onNodeWithText("Alerts arrive only while Peeper is open on this phone.").assertIsDisplayed()
        val first = FakeData.notifications.first()
        compose.onNodeWithContentDescription(first.cameraName, substring = true).performClick()
        assertEquals(first.id, opened.single().id)
    }
}
