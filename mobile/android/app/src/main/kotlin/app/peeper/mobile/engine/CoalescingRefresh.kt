package app.peeper.mobile.engine

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.util.concurrent.atomic.AtomicBoolean

/** Serializes refresh work and folds overlapping requests into one follow-up refresh. */
internal class CoalescingRefresh(private val refresh: suspend () -> Unit) {
    private val mutex = Mutex()
    private val requested = AtomicBoolean(false)

    suspend fun run() {
        requested.set(true)
        mutex.withLock {
            while (requested.getAndSet(false)) refresh()
        }
    }
}
