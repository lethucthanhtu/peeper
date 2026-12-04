package app.peeper.mobile.core.model

/** One chip of the camera tab. [source] is null for the "all" chip. */
enum class SourceFilter(val source: CameraSource?) {
    ALL(null),
    LAN(CameraSource.LAN),
    EZVIZ(CameraSource.EZVIZ),
    IMOU(CameraSource.IMOU),
}

data class SourceChip(val filter: SourceFilter, val count: Int)

/**
 * "All" always comes first with the total; a source chip appears only while it has cameras,
 * so the bar never offers a filter that would show an empty grid.
 */
fun sourceChips(cameras: List<CameraUi>): List<SourceChip> {
    val chips = mutableListOf(SourceChip(SourceFilter.ALL, cameras.size))
    for (filter in SourceFilter.entries) {
        val source = filter.source ?: continue
        val count = cameras.count { it.source == source }
        if (count > 0) chips += SourceChip(filter, count)
    }
    return chips
}

/** A selected chip whose cameras are all gone falls back to "all". */
fun effectiveFilter(selected: SourceFilter, chips: List<SourceChip>): SourceFilter =
    if (chips.any { it.filter == selected }) selected else SourceFilter.ALL

fun List<CameraUi>.filteredBy(filter: SourceFilter): List<CameraUi> {
    val source = filter.source ?: return this
    return filter { it.source == source }
}

/** One chip of the notification tab. */
enum class NotificationFilter { ALL, PERSON, MOTION, OTHER }

data class NotificationChip(val filter: NotificationFilter, val count: Int)

private fun NotificationKind.group(): NotificationFilter = when (this) {
    NotificationKind.PERSON -> NotificationFilter.PERSON
    NotificationKind.MOTION -> NotificationFilter.MOTION
    NotificationKind.SOUND,
    NotificationKind.LOW_BATTERY,
    NotificationKind.OFFLINE,
    NotificationKind.OTHER,
    -> NotificationFilter.OTHER
}

fun notificationChips(items: List<NotificationUi>): List<NotificationChip> =
    NotificationFilter.entries.map { f ->
        NotificationChip(
            f,
            if (f == NotificationFilter.ALL) items.size else items.count { it.kind.group() == f },
        )
    }

fun List<NotificationUi>.filteredBy(filter: NotificationFilter): List<NotificationUi> =
    if (filter == NotificationFilter.ALL) this else filter { it.kind.group() == filter }

fun List<NotificationUi>.unreadCount(): Int = count { !it.read }