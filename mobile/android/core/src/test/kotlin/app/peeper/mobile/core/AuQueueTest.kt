package app.peeper.mobile.core

import app.peeper.mobile.core.video.AuQueue
import app.peeper.mobile.core.video.EncodedAu
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class AuQueueTest {
    private fun key(pts: Long) = EncodedAu(byteArrayOf(1), pts, keyframe = true)
    private fun delta(pts: Long) = EncodedAu(byteArrayOf(2), pts, keyframe = false)

    private fun AuQueue.drainPts(): List<Long> = generateSequence { poll() }.map { it.ptsUs }.toList()

    @Test
    fun deltaFramesBeforeTheFirstKeyFrameAreDropped() {
        val q = AuQueue(4)
        assertFalse(q.offer(delta(1)))
        assertFalse(q.offer(delta(2)))
        assertEquals(0, q.size)
        assertEquals(2, q.droppedCount)
        assertTrue(q.offer(key(3)))
        assertTrue(q.offer(delta(4)))
        assertEquals(listOf(3L, 4L), q.drainPts())
    }

    @Test
    fun framesComeOutInOrder() {
        val q = AuQueue(8)
        q.offer(key(1)); q.offer(delta(2)); q.offer(delta(3))
        assertEquals(listOf(1L, 2L, 3L), q.drainPts())
        assertNull(q.poll())
    }

    @Test
    fun deltaAtAFullQueueIsDroppedAndTheStreamWaitsForAKeyFrame() {
        val q = AuQueue(2)
        q.offer(key(1)); q.offer(delta(2))
        assertFalse(q.offer(delta(3)))
        assertEquals(1, q.droppedCount)
        // The consumer catches up, but delta frames still cannot follow the missing one.
        assertEquals(listOf(1L, 2L), q.drainPts())
        assertFalse(q.offer(delta(4)))
        assertTrue(q.offer(key(5)))
        assertTrue(q.offer(delta(6)))
        assertEquals(listOf(5L, 6L), q.drainPts())
    }

    @Test
    fun keyFrameAtAFullQueueReplacesTheBacklog() {
        val q = AuQueue(2)
        q.offer(key(1)); q.offer(delta(2))
        assertTrue(q.offer(key(3)))
        assertEquals(2, q.droppedCount)
        assertEquals(listOf(3L), q.drainPts())
    }

    @Test
    fun queueNeverExceedsItsCapacity() {
        val q = AuQueue(3)
        for (i in 0 until 100L) q.offer(if (i % 10 == 0L) key(i) else delta(i))
        assertTrue(q.size <= 3)
    }

    @Test
    fun resetEmptiesAndWaitsForAKeyFrame() {
        val q = AuQueue(4)
        q.offer(key(1)); q.offer(delta(2))
        q.reset()
        assertEquals(0, q.size)
        assertEquals(0, q.droppedCount)
        assertFalse(q.offer(delta(3)))
        assertTrue(q.offer(key(4)))
    }

    @Test
    fun pushBackPutsTheUnitAtTheHead() {
        val q = AuQueue(4)
        val a = key(1)
        q.offer(a); q.offer(delta(2))
        val taken = q.poll()!!
        q.pushBack(taken)
        assertSame(a, q.poll())
    }

    @Test(expected = IllegalArgumentException::class)
    fun zeroCapacityIsRejected() {
        AuQueue(0)
    }
}
