package app.peeper.mobile.core

import app.peeper.mobile.core.model.NotificationKind
import app.peeper.mobile.core.model.TileIcon
import app.peeper.mobile.core.model.TileState
import app.peeper.mobile.core.model.Tone
import app.peeper.mobile.core.model.icon
import app.peeper.mobile.core.model.label
import app.peeper.mobile.core.model.labelKey
import app.peeper.mobile.core.model.showsVideo
import app.peeper.mobile.core.model.wantsStream
import app.peeper.mobile.core.model.tone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TileLookTest {
    @Test
    fun toneTableMatchesDesktop() {
        assertEquals(Tone.ONLINE, TileState.LIVE.tone())
        assertEquals(Tone.BUSY, TileState.CONNECTING.tone())
        assertEquals(Tone.BUSY, TileState.WAKING.tone())
        assertEquals(Tone.DANGER, TileState.FAILED.tone())
        assertEquals(Tone.DANGER, TileState.ALARM.tone())
        assertEquals(Tone.OFFLINE, TileState.OFFLINE.tone())
        assertEquals(Tone.OFFLINE, TileState.PAUSED.tone())
    }

    @Test
    fun everyStateHasItsOwnIconSoColourIsNeverTheOnlyCue() {
        val icons = TileState.entries.map { it.icon() }
        assertEquals(TileState.entries.size, icons.toSet().size)
        assertEquals(TileIcon.SIREN, TileState.ALARM.icon())
        assertEquals(TileIcon.MOON, TileState.WAKING.icon())
    }

    @Test
    fun everyStateHasADistinctWordInBothLanguages() {
        for (qualifier in listOf("", "-en")) {
            val catalog = XmlCatalog.load(qualifier)
            val words = TileState.entries.map { it.label(catalog) }
            assertTrue(words.all { it.isNotBlank() })
            assertEquals("duplicate words in '$qualifier'", words.size, words.toSet().size)
        }
    }

    @Test
    fun labelsAreTheExpectedWords() {
        val en = XmlCatalog.load("-en")
        assertEquals("Live", TileState.LIVE.label(en))
        assertEquals("Waking", TileState.WAKING.label(en))
        assertEquals("Paused", TileState.PAUSED.label(en))
        assertEquals("Trực tiếp", TileState.LIVE.label(XmlCatalog.load("")))
    }

    @Test
    fun onlyLiveAndAlarmShowVideo() {
        val showing = TileState.entries.filter { it.showsVideo() }
        assertEquals(listOf(TileState.LIVE, TileState.ALARM), showing)
        assertFalse(TileState.PAUSED.showsVideo())
    }

    @Test
    fun streamsAreRequestedOnlyForReachableStates() {
        val wanted = TileState.entries.filter { it.wantsStream() }
        assertEquals(
            listOf(TileState.LIVE, TileState.CONNECTING, TileState.WAKING, TileState.ALARM).toSet(),
            wanted.toSet(),
        )
    }

    @Test
    fun keysAreUniquePerStateAndKind() {
        assertEquals(TileState.entries.size, TileState.entries.map { it.labelKey() }.toSet().size)
        assertEquals(
            NotificationKind.entries.size,
            NotificationKind.entries.map { it.labelKey() }.toSet().size,
        )
    }
}
