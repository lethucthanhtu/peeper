package app.peeper.mobile.core.model

/**
 * Keys of the strings that pure logic needs. The Android app resolves them through
 * the `strings.xml` files under `res/values` and `res/values-en`; the JVM tests resolve them by parsing those same files, so the
 * logic and the real catalogues cannot drift apart.
 *
 * [resName] is the `<string name="...">` entry.
 */
enum class StringKey(val resName: String) {
    STATE_LIVE("state_live"),
    STATE_CONNECTING("state_connecting"),
    STATE_WAKING("state_waking"),
    STATE_FAILED("state_failed"),
    STATE_ALARM("state_alarm"),
    STATE_OFFLINE("state_offline"),
    STATE_PAUSED("state_paused"),

    TIME_JUST_NOW("time_just_now"),
    TIME_MINUTES_AGO("time_minutes_ago"),
    TIME_HOURS_AGO("time_hours_ago"),
    TIME_YESTERDAY("time_yesterday"),
    TIME_DAYS_AGO("time_days_ago"),

    NOTIF_PERSON("notif_person"),
    NOTIF_MOTION("notif_motion"),
    NOTIF_SOUND("notif_sound"),
    NOTIF_LOW_BATTERY("notif_low_battery"),
    NOTIF_OFFLINE("notif_offline"),
    NOTIF_OTHER("notif_other"),

    SHARP_ON("sharp_chip_on"),
    SHARP_OFF("sharp_chip_off"),
}

/** Looks a string up by key. `{n}` style placeholders are written as `%1$s` in the catalogue. */
fun interface StringCatalog {
    fun get(key: StringKey, vararg args: String): String
}