package app.peeper.mobile.ui.theme

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class ThemeTokenTest {
    @Test
    fun accentOutlinesAndPrimaryFillKeepTheDesktopRolesInBothThemes() {
        assertEquals(Color(0xFF1A5FCC), HearthLight.accent)
        assertEquals(Color(0xFF2060CE), HearthLight.accentFill)
        assertEquals(Color.White, HearthLight.onAccent)
        assertEquals(Color(0xFF5B9BFF), HearthDark.accent)
        assertEquals(Color(0xFF2868D6), HearthDark.accentFill)
        assertEquals(Color.White, HearthDark.onAccent)
        assertNotEquals(HearthLight.accent, HearthLight.accentFill)
        assertNotEquals(HearthDark.accent, HearthDark.accentFill)
    }
}
