package app.peeper.mobile

import android.app.Application
import app.peeper.mobile.engine.EngineRepository
import app.peeper.mobile.video.DecoderSettings
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/**
 * Holds the one [EngineRepository] and the one [DecoderSettings] of the process. The engine
 * itself is created on first use.
 */
class PeeperApp : Application() {
    val repository: EngineRepository by lazy {
        EngineRepository(this, CoroutineScope(SupervisorJob() + Dispatchers.Default))
    }
    val decoders: DecoderSettings by lazy { DecoderSettings(this) }
}
