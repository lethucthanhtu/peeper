package app.peeper.mobile.engine

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

class CoalescingRefreshTest {
    @Test
    fun overlappingRequestsRunOneFollowUpInsteadOfBeingDropped() = runBlocking {
        val firstStarted = CompletableDeferred<Unit>()
        val finishFirst = CompletableDeferred<Unit>()
        var refreshCount = 0
        val refresh = CoalescingRefresh {
            refreshCount++
            if (refreshCount == 1) {
                firstStarted.complete(Unit)
                finishFirst.await()
            }
        }

        val active = async { refresh.run() }
        firstStarted.await()
        val userRefresh = async(start = CoroutineStart.UNDISPATCHED) { refresh.run() }
        val anotherRequest = async(start = CoroutineStart.UNDISPATCHED) { refresh.run() }
        finishFirst.complete(Unit)

        active.await()
        userRefresh.await()
        anotherRequest.await()
        assertEquals(2, refreshCount)
    }
}
