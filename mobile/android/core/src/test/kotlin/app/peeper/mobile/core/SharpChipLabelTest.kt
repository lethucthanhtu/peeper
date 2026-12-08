package app.peeper.mobile.core

import app.peeper.mobile.core.model.SharpChip
import app.peeper.mobile.core.model.label
import org.junit.Assert.assertEquals
import org.junit.Test

class SharpChipLabelTest {
    @Test
    fun labelsComeFromTheShippedCatalogues() {
        val vi = XmlCatalog.load("")
        val en = XmlCatalog.load("-en")
        assertEquals("Nét hơn", SharpChip.ON.label(vi))
        assertEquals("Sharp", SharpChip.ON.label(en))
        assertEquals("Sharp off", SharpChip.OFF.label(en))
        assertEquals("Nét hơn: tắt", SharpChip.OFF.label(vi))
    }
}
