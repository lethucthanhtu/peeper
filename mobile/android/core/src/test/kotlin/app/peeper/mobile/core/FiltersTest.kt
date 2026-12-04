package app.peeper.mobile.core

import app.peeper.mobile.core.model.CameraSource
import app.peeper.mobile.core.model.CameraUi
import app.peeper.mobile.core.model.NotificationFilter
import app.peeper.mobile.core.model.NotificationKind
import app.peeper.mobile.core.model.NotificationUi
import app.peeper.mobile.core.model.SourceFilter
import app.peeper.mobile.core.model.TileState
import app.peeper.mobile.core.model.effectiveFilter
import app.peeper.mobile.core.model.filteredBy
import app.peeper.mobile.core.model.notificationChips
import app.peeper.mobile.core.model.sourceChips
import app.peeper.mobile.core.model.unreadCount
import org.junit.Assert.assertEquals
import org.junit.Test

class FiltersTest {
    private fun cam(id: String, source: CameraSource) =
        CameraUi(id, id, source, "model", TileState.LIVE, hasPtz = false, hasLive = true)

    private fun note(id: String, kind: NotificationKind, read: Boolean = false) =
        NotificationUi(id, "c", "Cam", kind, at = 0, read = read, hasPicture = false)

    private val cameras = listOf(
        cam("a", CameraSource.LAN),
        cam("b", CameraSource.LAN),
        cam("c", CameraSource.EZVIZ),
    )

    @Test
    fun chipsCountPerSourceAndHideEmptyOnes() {
        val chips = sourceChips(cameras)
        assertEquals(
            listOf(SourceFilter.ALL to 3, SourceFilter.LAN to 2, SourceFilter.EZVIZ to 1),
            chips.map { it.filter to it.count },
        )
    }

    @Test
    fun emptyListStillOffersAll() {
        assertEquals(listOf(SourceFilter.ALL to 0), sourceChips(emptyList()).map { it.filter to it.count })
    }

    @Test
    fun filteringKeepsOrderAndSource() {
        assertEquals(listOf("a", "b"), cameras.filteredBy(SourceFilter.LAN).map { it.id })
        assertEquals(cameras, cameras.filteredBy(SourceFilter.ALL))
        assertEquals(emptyList<CameraUi>(), cameras.filteredBy(SourceFilter.IMOU))
    }

    @Test
    fun vanishedSelectionFallsBackToAll() {
        val chips = sourceChips(cameras)
        assertEquals(SourceFilter.LAN, effectiveFilter(SourceFilter.LAN, chips))
        assertEquals(SourceFilter.ALL, effectiveFilter(SourceFilter.IMOU, chips))
    }

    @Test
    fun notificationChipsGroupTheMinorKindsAsOther() {
        val items = listOf(
            note("1", NotificationKind.PERSON),
            note("2", NotificationKind.MOTION),
            note("3", NotificationKind.MOTION),
            note("4", NotificationKind.SOUND),
            note("5", NotificationKind.LOW_BATTERY),
            note("6", NotificationKind.OFFLINE),
            note("7", NotificationKind.OTHER),
        )
        assertEquals(
            listOf(
                NotificationFilter.ALL to 7,
                NotificationFilter.PERSON to 1,
                NotificationFilter.MOTION to 2,
                NotificationFilter.OTHER to 4,
            ),
            notificationChips(items).map { it.filter to it.count },
        )
        assertEquals(listOf("4", "5", "6", "7"), items.filteredBy(NotificationFilter.OTHER).map { it.id })
        assertEquals(7, items.filteredBy(NotificationFilter.ALL).size)
    }

    @Test
    fun unreadCountIgnoresReadItems() {
        val items = listOf(
            note("1", NotificationKind.PERSON, read = true),
            note("2", NotificationKind.MOTION),
            note("3", NotificationKind.MOTION),
        )
        assertEquals(2, items.unreadCount())
    }
}
