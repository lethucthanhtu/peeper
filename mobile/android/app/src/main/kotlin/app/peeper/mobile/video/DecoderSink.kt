package app.peeper.mobile.video

import android.media.MediaCodec
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.view.Surface
import app.peeper.mobile.core.model.EndReason
import app.peeper.mobile.core.video.AuQueue
import app.peeper.mobile.core.video.Codec
import app.peeper.mobile.core.video.CodecDescriptor
import app.peeper.mobile.core.video.DecoderChoice
import app.peeper.mobile.core.video.DecoderMode
import app.peeper.mobile.core.video.EncodedAu
import app.peeper.mobile.core.video.buildCsd
import app.peeper.mobile.core.video.planDecoders
import app.peeper.mobile.engine.toUi
import uniffi.camdeck_mobile.AccessUnit
import uniffi.camdeck_mobile.StreamEnd
import uniffi.camdeck_mobile.VideoCodec
import uniffi.camdeck_mobile.VideoFormat
import uniffi.camdeck_mobile.VideoSink
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicReference

/**
 * Feeds the engine's Annex-B access units to a MediaCodec decoder that renders straight to a
 * [Surface]. One instance lives with one video view.
 *
 * Which decoder: the [DecoderMode] in [settings] is read at every [open]. The decoders are tried
 * in the order [planDecoders] gives, and the one that starts is reported to [settings] so the UI
 * can show it. A mode change takes effect at the next [open].
 *
 * Threading: the engine calls the [VideoSink] returned by [open] on its own threads. Those
 * callbacks only hand data to a bounded [AuQueue] and never wait for the codec, so the engine
 * thread is never blocked. A dedicated decoder thread per [open] owns every MediaCodec call.
 * Latency wins over completeness: when the codec cannot keep up the queue drops frames (see
 * [AuQueue]) and the picture resumes at the next key frame.
 *
 * Lifecycle: [open] when the screen is visible, [close] when it leaves or the app goes to the
 * background; [close] releases the codec. Every [open] returns a fresh sink and calls from an
 * older one are ignored, so a stream that is still shutting down cannot disturb the next one.
 */
class DecoderSink(
    private val settings: DecoderSettings,
    private val onEnded: (EndReason) -> Unit,
) {
    private var current: Run? = null // guarded by this

    @Volatile private var surface: Surface? = null

    /** Starts decoding and returns the sink to hand to the engine. */
    @Synchronized
    fun open(): VideoSink {
        val previous = current
        previous?.cancel()
        val run = Run(previous)
        current = run
        run.start()
        return run.sink
    }

    /** Stops decoding and releases the codec. Safe to call repeatedly. */
    @Synchronized
    fun close() {
        current?.cancel()
        current = null
    }

    /** The render target; null while the SurfaceView has no surface. Called on the main thread. */
    @Synchronized
    fun setSurface(s: Surface?) {
        surface = s
        current?.wake()
    }

    /** Ends the picture without involving the engine, for example when the stream failed to start. */
    @Synchronized
    fun fail(reason: EndReason) {
        current?.end(reason)
    }

    private inner class Run(private var previous: Run?) : Thread("peeper-decoder") {
        private val mode = settings.mode.value
        val queue = AuQueue(QUEUE_CAPACITY)
        private val lock = Object()
        private val pendingFormat = AtomicReference<VideoFormat?>(null)
        private val pendingEnd = AtomicReference<EndReason?>(null)

        @Volatile private var cancelled = false

        val sink = object : VideoSink {
            override fun onFormat(format: VideoFormat) {
                if (cancelled) return
                queue.reset()
                pendingFormat.set(format)
                wake()
            }

            override fun onAccessUnit(au: AccessUnit) {
                if (cancelled) return
                queue.offer(EncodedAu(au.data, au.ptsUs, au.keyframe))
                wake()
            }

            override fun onEnd(reason: StreamEnd) {
                end(reason.toUi())
            }
        }

        fun cancel() {
            cancelled = true
            wake()
        }

        fun end(reason: EndReason) {
            pendingEnd.set(reason)
            wake()
        }

        fun wake() {
            synchronized(lock) { lock.notifyAll() }
        }

        private fun idleWait(ms: Long) {
            synchronized(lock) { if (!cancelled) lock.wait(ms) }
        }

        override fun run() {
            // The previous run may still be releasing a codec that holds the same surface.
            try {
                previous?.join(JOIN_TIMEOUT_MS)
            } catch (_: InterruptedException) {
                return
            }
            previous = null

            var codec: MediaCodec? = null
            var codecFormat: VideoFormat? = null
            var codecSurface: Surface? = null
            var needKey = true
            var format: VideoFormat? = null
            try {
                while (!cancelled) {
                    pendingEnd.getAndSet(null)?.let { reason ->
                        if (reason != EndReason.STOPPED) onEnded(reason)
                        return
                    }
                    pendingFormat.getAndSet(null)?.let { format = it }

                    val wantFormat = format
                    val wantSurface = surface?.takeIf { it.isValid }
                    if (wantFormat == null || wantSurface == null) {
                        // Nothing to decode with or render to: let go of the codec and wait.
                        codec.releaseQuietly()
                        settings.report(this, null)
                        codec = null
                        codecFormat = null
                        codecSurface = null
                        idleWait(IDLE_WAIT_MS)
                        continue
                    }

                    if (codec == null || wantFormat !== codecFormat || wantSurface !== codecSurface) {
                        codec.releaseQuietly()
                        val made = createDecoder(wantFormat, wantSurface, mode)
                        if (made == null) {
                            settings.report(this, null)
                            if (!cancelled) onEnded(EndReason.UNSUPPORTED)
                            return
                        }
                        codec = made.first
                        settings.report(this, made.second)
                        codecFormat = wantFormat
                        codecSurface = wantSurface
                        needKey = true // a fresh codec can only start on a key frame
                    }

                    val worked = pump(this, codec, needKey)
                    needKey = worked.needKey
                    if (!worked.busy) idleWait(CODEC_WAIT_MS)
                }
            } catch (e: MediaCodec.CodecException) {
                if (!cancelled) onEnded(EndReason.ERROR)
            } catch (e: IllegalStateException) {
                if (!cancelled) onEnded(EndReason.ERROR)
            } finally {
                codec.releaseQuietly()
                settings.report(this, null)
            }
        }
    }

    private class PumpResult(val busy: Boolean, val needKey: Boolean)

    /** One round of draining output and feeding one input unit. */
    private fun pump(run: Run, codec: MediaCodec, needKeyIn: Boolean): PumpResult {
        var busy = false
        val info = MediaCodec.BufferInfo()
        while (true) {
            val out = codec.dequeueOutputBuffer(info, 0)
            if (out >= 0) {
                codec.releaseOutputBuffer(out, true)
                busy = true
            } else if (out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                busy = true
            } else {
                break
            }
        }

        var needKey = needKeyIn
        val au = run.queue.poll() ?: return PumpResult(busy, needKey)
        if (!au.keyframe && needKey) {
            return PumpResult(true, needKey)
        }
        val index = codec.dequeueInputBuffer(INPUT_TIMEOUT_US)
        if (index < 0) {
            // The codec's input is full: put the unit back. The queue's own drop policy handles
            // the backlog that builds up while it stays full.
            run.queue.pushBack(au)
            return PumpResult(busy, needKey)
        }
        val buffer = codec.getInputBuffer(index)
        if (buffer == null || buffer.capacity() < au.data.size) {
            codec.queueInputBuffer(index, 0, 0, 0, 0) // return the slot unused
            return PumpResult(true, needKey)
        }
        buffer.clear()
        buffer.put(au.data)
        val flags = if (au.keyframe) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
        codec.queueInputBuffer(index, 0, au.data.size, au.ptsUs, flags)
        needKey = false
        return PumpResult(true, needKey)
    }

    /** Starts the first decoder of the plan that configures, or returns null when none does. */
    private fun createDecoder(format: VideoFormat, surface: Surface, mode: DecoderMode): Pair<MediaCodec, DecoderChoice>? {
        val codec = when (format.codec) {
            VideoCodec.H264 -> Codec.H264
            VideoCodec.H265 -> Codec.H265
        }
        val csd = buildCsd(codec, format.parameterSets) ?: return null
        val mime = if (codec == Codec.H264) MediaFormat.MIMETYPE_VIDEO_AVC else MediaFormat.MIMETYPE_VIDEO_HEVC
        for (choice in planDecoders(mode, installedDecoders, mime)) {
            // A new format per attempt: configure() reads the csd buffers.
            val media = MediaFormat.createVideoFormat(mime, format.width.toInt(), format.height.toInt()).apply {
                setByteBuffer("csd-0", ByteBuffer.wrap(csd.csd0))
                csd.csd1?.let { setByteBuffer("csd-1", ByteBuffer.wrap(it)) }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                }
            }
            var created: MediaCodec? = null
            try {
                created = MediaCodec.createByCodecName(choice.name)
                created.configure(media, surface, null, 0)
                created.start()
                return created to choice
            } catch (_: Exception) {
                created.releaseQuietly()
            }
        }
        return null
    }

    private fun MediaCodec?.releaseQuietly() {
        if (this == null) return
        try {
            stop()
        } catch (_: Exception) {
        }
        try {
            release()
        } catch (_: Exception) {
        }
    }

    private companion object {
        /** Every non-encoder of the phone's regular codec list, in the phone's own preference order. */
        val installedDecoders: List<CodecDescriptor> by lazy {
            val flags = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { !it.isEncoder }.map { info ->
                CodecDescriptor(
                    name = info.name,
                    mimeTypes = info.supportedTypes.toList(),
                    hardwareAccelerated = if (flags) info.isHardwareAccelerated else null,
                    softwareOnly = if (flags) info.isSoftwareOnly else null,
                )
            }
        }

        /** Eight units is about a quarter of a second at 30 fps: enough to ride out a hiccup. */
        const val QUEUE_CAPACITY = 8
        const val IDLE_WAIT_MS = 100L
        const val CODEC_WAIT_MS = 5L
        const val INPUT_TIMEOUT_US = 5_000L
        const val JOIN_TIMEOUT_MS = 500L
    }
}
