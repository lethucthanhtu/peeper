package app.peeper.mobile

import android.app.Application
import app.peeper.mobile.engine.EngineRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/** Holds the one [EngineRepository] of the process. The engine itself is created on first use. */
class PeeperApp : Application() {
    val repository: EngineRepository by lazy {
        EngineRepository(this, CoroutineScope(SupervisorJob() + Dispatchers.Default))
    }
}
