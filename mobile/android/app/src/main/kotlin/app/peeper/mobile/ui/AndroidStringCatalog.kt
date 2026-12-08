package app.peeper.mobile.ui

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import app.peeper.mobile.R
import app.peeper.mobile.core.model.StringCatalog
import app.peeper.mobile.core.model.StringKey

/** Resolves the pure-logic string keys through the app's resources (Vietnamese default, English override). */
class AndroidStringCatalog(private val context: Context) : StringCatalog {
    override fun get(key: StringKey, vararg args: String): String = context.getString(key.resId(), *args)
}

/** A catalogue that follows the current configuration, so a language change relabels the screen. */
@Composable
fun rememberCatalog(): StringCatalog {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    return remember(context, configuration) { AndroidStringCatalog(context) }
}

private fun StringKey.resId(): Int = when (this) {
    StringKey.STATE_LIVE -> R.string.state_live
    StringKey.STATE_CONNECTING -> R.string.state_connecting
    StringKey.STATE_WAKING -> R.string.state_waking
    StringKey.STATE_FAILED -> R.string.state_failed
    StringKey.STATE_ALARM -> R.string.state_alarm
    StringKey.STATE_OFFLINE -> R.string.state_offline
    StringKey.STATE_PAUSED -> R.string.state_paused
    StringKey.TIME_JUST_NOW -> R.string.time_just_now
    StringKey.TIME_MINUTES_AGO -> R.string.time_minutes_ago
    StringKey.TIME_HOURS_AGO -> R.string.time_hours_ago
    StringKey.TIME_YESTERDAY -> R.string.time_yesterday
    StringKey.TIME_DAYS_AGO -> R.string.time_days_ago
    StringKey.NOTIF_PERSON -> R.string.notif_person
    StringKey.NOTIF_MOTION -> R.string.notif_motion
    StringKey.NOTIF_SOUND -> R.string.notif_sound
    StringKey.NOTIF_LOW_BATTERY -> R.string.notif_low_battery
    StringKey.NOTIF_OFFLINE -> R.string.notif_offline
    StringKey.NOTIF_OTHER -> R.string.notif_other
    StringKey.SHARP_ON -> R.string.sharp_chip_on
    StringKey.SHARP_OFF -> R.string.sharp_chip_off
}
