package app.peeper.mobile.core

import app.peeper.mobile.core.model.FieldError
import app.peeper.mobile.core.model.LanField
import app.peeper.mobile.core.model.LanForm
import app.peeper.mobile.core.model.onvifPortNumber
import app.peeper.mobile.core.model.rtspPortNumber
import app.peeper.mobile.core.model.validateLanForm
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LanFormTest {
    private val good = LanForm(name = "Front door", host = "192.168.1.20")

    @Test
    fun defaultsPlusNameAndHostAreValid() {
        val result = validateLanForm(good)
        assertTrue(result.ok)
        assertEquals(554, good.rtspPortNumber())
        assertEquals(80, good.onvifPortNumber())
    }

    @Test
    fun emptyFormReportsRequiredFields() {
        val result = validateLanForm(LanForm())
        assertEquals(FieldError.REQUIRED, result.errors[LanField.NAME])
        assertEquals(FieldError.REQUIRED, result.errors[LanField.HOST])
        assertFalse(LanField.RTSP_PORT in result.errors)
    }

    @Test
    fun blankNameIsRequired() {
        assertEquals(FieldError.REQUIRED, validateLanForm(good.copy(name = "   ")).errors[LanField.NAME])
    }

    @Test
    fun hostAcceptsIpv4AndNames() {
        for (host in listOf("10.0.0.1", "255.255.255.255", "cam", "front-door.local", " 192.168.0.5 ")) {
            assertTrue("accepted: $host", validateLanForm(good.copy(host = host)).ok)
        }
    }

    @Test
    fun hostRejectsSchemesPortsPathsAndBadNumbers() {
        val bad = listOf(
            "http://10.0.0.1", "10.0.0.1:554", "10.0.0.1/stream", "a b", "300.1.1.1",
            "1.2.3", "1.2.3.4.5", "-cam", "cam-", "a..b", "user@host", "ca_m",
        )
        for (host in bad) {
            assertEquals(
                "rejected: $host",
                FieldError.INVALID_HOST,
                validateLanForm(good.copy(host = host)).errors[LanField.HOST],
            )
        }
    }

    @Test
    fun portsMustBeBetween1And65535() {
        for (port in listOf("1", "554", "65535", " 8554 ")) {
            assertTrue("accepted: $port", validateLanForm(good.copy(rtspPort = port, onvifPort = port)).ok)
        }
        for (port in listOf("", "0", "65536", "-1", "80a", "1.5", "999999", "٣")) {
            val errors = validateLanForm(good.copy(rtspPort = port, onvifPort = port)).errors
            assertEquals("rtsp rejected: $port", FieldError.INVALID_PORT, errors[LanField.RTSP_PORT])
            assertEquals("onvif rejected: $port", FieldError.INVALID_PORT, errors[LanField.ONVIF_PORT])
        }
    }

    @Test
    fun optionalFieldsNeverBlockSubmit() {
        val form = good.copy(username = "", password = "", mainPath = "", subPath = "")
        assertTrue(validateLanForm(form).ok)
    }
}
