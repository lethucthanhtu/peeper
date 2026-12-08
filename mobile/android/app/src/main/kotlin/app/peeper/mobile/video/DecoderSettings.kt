package app.peeper.mobile.video

import android.content.Context
import app.peeper.mobile.core.video.DecoderChoice
import app.peeper.mobile.core.video.DecoderMode
import app.peeper.mobile.core.video.summarize
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * The video decoder choice and what is decoding right now. One instance lives with the process.
 *
 * [mode] is stored in the app's private preferences. [active] is what the running decoders
 * report through [report]; it is empty while no picture plays, and [lastUsed] keeps the most
 * recent decoder so Settings can still say what the last picture used.
 */
class DecoderSettings(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private val _mode = MutableStateFlow(DecoderMode.fromKey(prefs.getString(KEY_MODE, null)))
    val mode: StateFlow<DecoderMode> = _mode.asStateFlow()

    private val running = LinkedHashMap<Any, DecoderChoice>() // guarded by this
    private val _active = MutableStateFlow<DecoderChoice?>(null)
    val active: StateFlow<DecoderChoice?> = _active.asStateFlow()
    private val _lastUsed = MutableStateFlow<DecoderChoice?>(null)
    val lastUsed: StateFlow<DecoderChoice?> = _lastUsed.asStateFlow()

    fun setMode(mode: DecoderMode) {
        prefs.edit().putString(KEY_MODE, mode.key).apply()
        _mode.value = mode
    }

    /** A decoder owned by [owner] started ([choice]) or stopped (null). */
    @Synchronized
    fun report(owner: Any, choice: DecoderChoice?) {
        if (choice == null) running.remove(owner) else running[owner] = choice
        _active.value = summarize(running.values.toList())
        if (choice != null) _lastUsed.value = choice
    }

    private companion object {
        const val PREFS = "peeper_decoder"
        const val KEY_MODE = "mode"
    }
}
