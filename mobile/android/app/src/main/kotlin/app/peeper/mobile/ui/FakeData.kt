package app.peeper.mobile.ui

import app.peeper.mobile.core.model.AccountUi
import app.peeper.mobile.core.model.CameraSource
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.NotificationKind
import app.peeper.mobile.core.model.NotificationUi
import app.peeper.mobile.core.model.TileState

/** Invented data for @Preview functions. Nothing here is a real camera, account or address. */
internal object FakeData {
    const val NOW = 1_800_000_000L

    val cameras = listOf(
        CameraUi("c1", "Cổng trước", CameraSource.LAN, "Model A", TileState.LIVE, hasPtz = true, hasLive = true),
        CameraUi("c2", "Phòng khách", CameraSource.EZVIZ, "Model B", TileState.CONNECTING, hasPtz = false, hasLive = true),
        CameraUi("c3", "Sân sau", CameraSource.IMOU, "Model C", TileState.ALARM, hasPtz = false, hasLive = true),
        CameraUi("c4", "Garage", CameraSource.LAN, "Model A", TileState.OFFLINE, hasPtz = false, hasLive = false),
        CameraUi("c5", "Bếp", CameraSource.EZVIZ, "Model B", TileState.WAKING, hasPtz = false, hasLive = true),
        CameraUi("c6", "Ban công", CameraSource.IMOU, "Model C", TileState.FAILED, hasPtz = false, hasLive = true),
        CameraUi("c7", "Hành lang", CameraSource.LAN, "Model A", TileState.PAUSED, hasPtz = false, hasLive = true),
    )

    val notifications = listOf(
        NotificationUi("n1", "c1", "Cổng trước", NotificationKind.PERSON, NOW - 120, read = false, hasPicture = false),
        NotificationUi("n2", "c3", "Sân sau", NotificationKind.MOTION, NOW - 7_200, read = false, hasPicture = false),
        NotificationUi("n3", "c2", "Phòng khách", NotificationKind.LOW_BATTERY, NOW - 90_000, read = true, hasPicture = false),
    )

    val accounts = listOf(
        AccountUi("a1", CameraSource.EZVIZ, "demo@example.invalid", 2),
        AccountUi("a2", CameraSource.IMOU, "app-id-0000", 1),
    )
}
