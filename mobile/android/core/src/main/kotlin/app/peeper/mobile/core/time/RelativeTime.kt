package app.peeper.mobile.core.time

import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.StringKey

/**
 * Same rules as the desktop `format_relative_time`: under a minute "just now", then minutes,
 * hours, "yesterday" up to two days, then days. A time in the future counts as "just now".
 * Both arguments are unix seconds.
 */
fun relativeTime(nowSec: Long, atSec: Long, catalog: StringCatalog): String {
    val elapsed = (nowSec - atSec).coerceAtLeast(0)
    return when {
        elapsed < 60 -> catalog.get(StringKey.TIME_JUST_NOW)
        elapsed < 3_600 -> catalog.get(StringKey.TIME_MINUTES_AGO, (elapsed / 60).toString())
        elapsed < 86_400 -> catalog.get(StringKey.TIME_HOURS_AGO, (elapsed / 3_600).toString())
        elapsed < 172_800 -> catalog.get(StringKey.TIME_YESTERDAY)
        else -> catalog.get(StringKey.TIME_DAYS_AGO, (elapsed / 86_400).toString())
    }
}