package app.peeper.mobile.settings

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.peeper.mobile.core.model.SharperZoomMode

/**
 * The app's few plain preferences. Nothing secret goes here (accounts live in the keystore
 * vault); a value survives a restart through SharedPreferences and is also a Compose state, so
 * every screen that reads it updates when it changes.
 */
class SettingsStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    /** "Sharper zoom": Auto (default) or Off. */
    var sharperZoom by mutableStateOf(SharperZoomMode.fromStorage(prefs.getString(KEY_SHARPER_ZOOM, null)))
        private set

    fun updateSharperZoom(mode: SharperZoomMode) {
        sharperZoom = mode
        prefs.edit().putString(KEY_SHARPER_ZOOM, mode.storage).apply()
    }

    private companion object {
        const val FILE = "peeper_settings"
        const val KEY_SHARPER_ZOOM = "sharper_zoom"
    }
}
