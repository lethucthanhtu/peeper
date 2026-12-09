package app.peeper.mobile.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavController
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import app.peeper.mobile.R
import app.peeper.mobile.core.model.NotificationFilter
import app.peeper.mobile.core.model.SourceFilter
import app.peeper.mobile.core.model.sharpPathAvailable
import app.peeper.mobile.core.model.unreadCount
import app.peeper.mobile.core.model.wantsStream
import app.peeper.mobile.engine.EngineRepository
import app.peeper.mobile.settings.SettingsStore
import app.peeper.mobile.ui.components.TileRadius
import app.peeper.mobile.ui.components.nowSeconds
import app.peeper.mobile.ui.icons.PeeperIcons
import app.peeper.mobile.ui.screens.AddCameraScreen
import app.peeper.mobile.ui.screens.CameraGridScreen
import app.peeper.mobile.ui.screens.NotificationsScreen
import app.peeper.mobile.ui.screens.SettingsScreen
import app.peeper.mobile.ui.theme.Hearth
import app.peeper.mobile.video.DecoderSettings
import app.peeper.mobile.video.LiveVideo
import kotlinx.coroutines.launch

private object Routes {
    const val CAMERAS = "cameras"
    const val NOTIFICATIONS = "notifications"
    const val SETTINGS = "settings"
    const val CAMERA = "camera/{id}"
    const val ADD = "add"

    fun camera(id: String) = "camera/${Uri.encode(id)}"
}

private val TOP_LEVEL = setOf(Routes.CAMERAS, Routes.NOTIFICATIONS, Routes.SETTINGS)

private fun NavController.navigateTop(route: String) = navigate(route) {
    popUpTo(graph.findStartDestination().id) { saveState = true }
    launchSingleTop = true
    restoreState = true
}

/** The whole app: bottom tabs, the camera and add-camera screens, and the foreground refresh. */
@Composable
fun PeeperRoot(repository: EngineRepository, decoders: DecoderSettings) {
    val nav = rememberNavController()
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val catalog = rememberCatalog()
    val settings = remember { SettingsStore(context) }

    // The repository does not load on its own; every return to the foreground reloads it.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { scope.launch { repository.refresh() } }

    val cameras by repository.cameras.collectAsStateWithLifecycle()
    val notifications by repository.notifications.collectAsStateWithLifecycle()
    val accounts by repository.accounts.collectAsStateWithLifecycle()
    val engineVersion by repository.engineVersion.collectAsStateWithLifecycle()
    val decoderMode by decoders.mode.collectAsStateWithLifecycle()
    val decoderNow by decoders.active.collectAsStateWithLifecycle()
    val decoderLast by decoders.lastUsed.collectAsStateWithLifecycle()
    val now by nowSeconds()

    var sourceFilter by rememberSaveable { mutableStateOf(SourceFilter.ALL) }
    var notificationFilter by rememberSaveable { mutableStateOf(NotificationFilter.ALL) }

    val route = nav.currentBackStackEntryAsState().value?.destination?.route
    val unread = remember(notifications) { notifications.unreadCount() }

    Scaffold(
        containerColor = Hearth.colors.bg,
        snackbarHost = { SnackbarHost(snackbar) },
        bottomBar = {
            if (route in TOP_LEVEL) BottomTabs(route, unread, nav)
        },
    ) { inner ->
        NavHost(
            navController = nav,
            startDestination = Routes.CAMERAS,
            modifier = Modifier.fillMaxSize().padding(inner).consumeWindowInsets(inner),
            // A SurfaceView does not animate with its parent, so screens switch without transitions
            // (UX-64 checked: a slide would leave the live picture behind for the length of the slide).
            enterTransition = { EnterTransition.None },
            exitTransition = { ExitTransition.None },
            popEnterTransition = { EnterTransition.None },
            popExitTransition = { ExitTransition.None },
        ) {
            composable(Routes.CAMERAS) {
                val load by repository.load.collectAsStateWithLifecycle()
                CameraGridScreen(
                    cameras = cameras,
                    catalog = catalog,
                    selected = sourceFilter,
                    onSelect = { sourceFilter = it },
                    onOpen = { nav.navigate(Routes.camera(it.id)) },
                    onAdd = { nav.navigate(Routes.ADD) },
                    load = load,
                    onRefresh = { if (!load.refreshing) scope.launch { repository.refreshCameras() } },
                    tileVideo = { camera ->
                        // Only tiles the grid has composed (the visible ones) ever open a stream.
                        if (camera.hasLive && camera.state.wantsStream()) {
                            LiveVideo(repository, decoders, camera.id, false, Modifier.fillMaxSize(), TileRadius, showEnd = false)
                        }
                    },
                )
            }
            composable(Routes.NOTIFICATIONS) {
                NotificationsScreen(
                    items = notifications,
                    catalog = catalog,
                    nowSec = now,
                    selected = notificationFilter,
                    onSelect = { notificationFilter = it },
                    onMarkAllRead = { scope.launch { repository.markAllRead() } },
                    picture = repository::picture,
                    onOpen = { item -> nav.navigate(Routes.camera(item.cameraId)) },
                )
            }
            composable(Routes.SETTINGS) {
                SettingsScreen(
                    accounts = accounts,
                    appVersion = remember { context.appVersionName() },
                    engineVersion = engineVersion,
                    decoderMode = decoderMode,
                    decoderNow = decoderNow,
                    decoderLast = decoderLast,
                    onDecoderMode = decoders::setMode,
                    onRemove = { account -> scope.launch { repository.removeAccount(account.id) } },
                    sharperZoom = settings.sharperZoom,
                    onSharperZoomChange = settings::updateSharperZoom,
                    sharpAvailable = sharpPathAvailable(Build.VERSION.SDK_INT),
                    onLanguage = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        { context.openAppLanguageSettings() }
                    } else {
                        null
                    },
                )
            }
            composable(Routes.CAMERA, arguments = listOf(navArgument("id") { type = NavType.StringType })) { entry ->
                val id = entry.arguments?.getString("id").orEmpty()
                CameraRoute(
                    repository = repository,
                    decoders = decoders,
                    cameraId = id,
                    camera = cameras.firstOrNull { it.id == id },
                    snackbar = snackbar,
                    settings = settings,
                    onBack = { nav.popBackStack() },
                    onRemoved = {
                        nav.popBackStack()
                        scope.launch { snackbar.showSnackbar(context.getString(R.string.camera_removed)) }
                    },
                )
            }
            composable(Routes.ADD) {
                AddCameraScreen(
                    onBack = { nav.popBackStack() },
                    onAddLan = repository::addLanCamera,
                    onDiscover = repository::discover,
                    onSignIn = repository::signIn,
                    onSubmitCode = repository::submitCode,
                    onDone = { added ->
                        nav.popBackStack()
                        if (added != null) {
                            scope.launch { snackbar.showSnackbar(context.resources.getQuantityString(R.plurals.cloud_added, added, added)) }
                        }
                    },
                )
            }
        }
    }
}

@Composable
private fun BottomTabs(route: String?, unread: Int, nav: NavController) {
    val colors = Hearth.colors
    NavigationBar(containerColor = colors.surface) {
        TabItem(Routes.CAMERAS, route, R.string.tab_cameras, PeeperIcons.Video, nav)
        TabItem(
            Routes.NOTIFICATIONS,
            route,
            R.string.tab_notifications,
            PeeperIcons.Bell,
            nav,
            badge = unread,
        )
        TabItem(Routes.SETTINGS, route, R.string.tab_settings, PeeperIcons.Gear, nav)
    }
}

@Composable
private fun RowScope.TabItem(
    target: String,
    current: String?,
    label: Int,
    icon: ImageVector,
    nav: NavController,
    badge: Int = 0,
) {
    val colors = Hearth.colors
    val badgeDescription = if (badge > 0) stringResource(R.string.unread_badge_desc, badge) else null
    NavigationBarItem(
        selected = current == target,
        onClick = { nav.navigateTop(target) },
        icon = {
            BadgedBox(
                badge = {
                    if (badge > 0) {
                        Badge(containerColor = colors.accent, contentColor = colors.onAccent) {
                            Text(if (badge > 99) "99+" else badge.toString())
                        }
                    }
                },
                modifier = Modifier.semantics { badgeDescription?.let { contentDescription = it } },
            ) {
                Icon(icon, contentDescription = null)
            }
        },
        label = { Text(stringResource(label)) },
        colors = NavigationBarItemDefaults.colors(
            selectedIconColor = colors.text,
            selectedTextColor = colors.text,
            indicatorColor = colors.surface3,
            unselectedIconColor = colors.text2,
            unselectedTextColor = colors.text2,
        ),
    )
}

@Suppress("DEPRECATION")
private fun Context.appVersionName(): String = try {
    packageManager.getPackageInfo(packageName, 0).versionName.orEmpty()
} catch (_: PackageManager.NameNotFoundException) {
    ""
}

/** Opens the system page that sets this app's own language (Android 13 and newer). */
private fun Context.openAppLanguageSettings() {
    val intent = Intent(Settings.ACTION_APP_LOCALE_SETTINGS, Uri.fromParts("package", packageName, null))
    try {
        startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        // Some builds drop the page; the section text already says the app follows the phone.
    }
}
