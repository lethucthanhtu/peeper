package app.peeper.mobile.core

import app.peeper.mobile.core.time.relativeTime
import org.junit.Assert.assertEquals
import org.junit.Test

class RelativeTimeTest {
    private val now = 1_800_000_000L
    private val en = XmlCatalog.load("-en")
    private val vi = XmlCatalog.load("")

    private fun en(ago: Long) = relativeTime(now, now - ago, en)
    private fun vi(ago: Long) = relativeTime(now, now - ago, vi)

    @Test
    fun underAMinuteIsJustNow() {
        assertEquals("Just now", en(0))
        assertEquals("Just now", en(59))
        assertEquals("Vừa xong", vi(30))
    }

    @Test
    fun futureTimesCountAsJustNow() {
        assertEquals("Just now", relativeTime(now, now + 500, en))
    }

    @Test
    fun minutesThenHours() {
        assertEquals("1 min ago", en(60))
        assertEquals("59 min ago", en(3_599))
        assertEquals("1 h ago", en(3_600))
        assertEquals("23 h ago", en(86_399))
        assertEquals("5 phút trước", vi(5 * 60))
        assertEquals("2 giờ trước", vi(2 * 3_600 + 10))
    }

    @Test
    fun yesterdayCoversTheSecondDay() {
        assertEquals("Yesterday", en(86_400))
        assertEquals("Yesterday", en(172_799))
        assertEquals("Hôm qua", vi(100_000))
    }

    @Test
    fun daysAfterTwoDays() {
        assertEquals("2 days ago", en(172_800))
        assertEquals("10 days ago", en(10 * 86_400 + 5))
        assertEquals("3 ngày trước", vi(3 * 86_400))
    }
}
