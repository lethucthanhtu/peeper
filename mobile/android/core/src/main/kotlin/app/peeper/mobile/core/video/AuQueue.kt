package app.peeper.mobile.core.video

/** One encoded access unit (Annex B). A plain copy of the engine's `AccessUnit`. */
class EncodedAu(val data: ByteArray, val ptsUs: Long, val keyframe: Boolean)

/**
 * Bounded hand-off between the engine thread (producer) and the decoder thread (consumer),
 * with the drop policy of live video: latency matters more than completeness, and the
 * producer must never block.
 *
 * - Until the first key frame arrives, delta frames are dropped (a decoder cannot start on one).
 * - A delta frame arriving at a full queue is dropped, and the stream then waits for the next
 *   key frame, because later delta frames would reference the missing one.
 * - A key frame arriving at a full queue replaces everything queued: the queued frames are
 *   older than the new picture and nothing references them any more.
 */
class AuQueue(private val capacity: Int) {
    init {
        require(capacity > 0) { "capacity must be positive" }
    }

    private val items = ArrayDeque<EncodedAu>()
    private var waitingForKey = true
    private var dropped = 0L

    /** Frames dropped since creation or the last [reset]. */
    @get:Synchronized
    val droppedCount: Long get() = dropped

    @get:Synchronized
    val size: Int get() = items.size

    /** Returns true when [au] was queued. Never blocks. */
    @Synchronized
    fun offer(au: EncodedAu): Boolean {
        if (!au.keyframe && waitingForKey) {
            dropped++
            return false
        }
        if (au.keyframe) {
            waitingForKey = false
        }
        if (items.size >= capacity) {
            if (au.keyframe) {
                dropped += items.size
                items.clear()
            } else {
                dropped++
                waitingForKey = true
                return false
            }
        }
        items.addLast(au)
        return true
    }

    /** Oldest queued unit, or null when empty. */
    @Synchronized
    fun poll(): EncodedAu? = items.removeFirstOrNull()

    /** Puts a unit the decoder could not take yet back at the head. Only used with a unit just polled. */
    @Synchronized
    fun pushBack(au: EncodedAu) {
        items.addFirst(au)
    }

    /** Empties the queue and waits for a key frame again (format change, surface change, restart). */
    @Synchronized
    fun reset() {
        items.clear()
        waitingForKey = true
        dropped = 0
    }
}