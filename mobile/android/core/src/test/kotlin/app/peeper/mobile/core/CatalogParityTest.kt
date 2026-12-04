package app.peeper.mobile.core

import app.peeper.mobile.core.model.StringKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class CatalogParityTest {
    @Test
    fun englishHasExactlyTheTranslatableKeysOfVietnamese() {
        val vi = XmlCatalog.translatableKeys("")
        val en = XmlCatalog.translatableKeys("-en")
        assertEquals("only in vi: ${vi - en}", emptySet<String>(), vi - en)
        assertEquals("only in en: ${en - vi}", emptySet<String>(), en - vi)
    }

    @Test
    fun everyStringKeyExistsInBothCatalogues() {
        for (qualifier in listOf("", "-en")) {
            val catalog = XmlCatalog.load(qualifier)
            for (key in StringKey.entries) {
                assertTrue("$qualifier is missing ${key.resName}", key.resName in catalog.keys)
            }
        }
    }

    @Test
    fun vietnameseKeepsItsDiacritics() {
        val vi = XmlCatalog.load("")
        assertEquals("Trực tiếp", vi.get(StringKey.STATE_LIVE))
        assertEquals("Ngoại tuyến", vi.get(StringKey.STATE_OFFLINE))
    }
}
