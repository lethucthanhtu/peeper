package app.peeper.mobile.core

import app.peeper.mobile.core.video.Codec
import app.peeper.mobile.core.video.buildCsd
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class CsdTest {
    private val vps = byteArrayOf(0x40, 1)
    private val sps = byteArrayOf(0x67, 2, 3)
    private val pps = byteArrayOf(0x68, 4)
    private val sc = byteArrayOf(0, 0, 0, 1)

    @Test
    fun h264SplitsSpsAndPps() {
        val csd = buildCsd(Codec.H264, listOf(sps, pps))!!
        assertArrayEquals(sc + sps, csd.csd0)
        assertArrayEquals(sc + pps, csd.csd1)
    }

    @Test
    fun h265ConcatenatesVpsSpsPpsIntoCsd0() {
        val csd = buildCsd(Codec.H265, listOf(vps, sps, pps))!!
        assertArrayEquals(sc + vps + sc + sps + sc + pps, csd.csd0)
        assertNull(csd.csd1)
    }

    @Test
    fun incompleteSetsAreRejected() {
        assertNull(buildCsd(Codec.H264, listOf(sps)))
        assertNull(buildCsd(Codec.H265, listOf(sps, pps)))
        assertNull(buildCsd(Codec.H264, emptyList()))
        assertNull(buildCsd(Codec.H264, listOf(sps, ByteArray(0))))
    }

    @Test
    fun extraSetsAreIgnored() {
        assertNotNull(buildCsd(Codec.H264, listOf(sps, pps, pps)))
    }
}
