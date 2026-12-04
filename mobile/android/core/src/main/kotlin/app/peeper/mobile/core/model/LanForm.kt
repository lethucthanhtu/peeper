package app.peeper.mobile.core.model

/** Raw text of the LAN form. Ports stay text until validated. */
data class LanForm(
    val name: String = "",
    val host: String = "",
    val rtspPort: String = DEFAULT_RTSP_PORT.toString(),
    val onvifPort: String = DEFAULT_ONVIF_PORT.toString(),
    val username: String = "",
    val password: String = "",
    val mainPath: String = "",
    val subPath: String = "",
) {
    companion object {
        const val DEFAULT_RTSP_PORT = 554
        const val DEFAULT_ONVIF_PORT = 80
    }
}

enum class LanField { NAME, HOST, RTSP_PORT, ONVIF_PORT }

enum class FieldError { REQUIRED, INVALID_HOST, INVALID_PORT }

/** The form is valid when [errors] is empty. */
data class LanValidation(val errors: Map<LanField, FieldError>) {
    val ok: Boolean get() = errors.isEmpty()
}

/** Ports as numbers; only meaningful after [validateLanForm] reported no error. */
fun LanForm.rtspPortNumber(): Int = rtspPort.trim().toInt()
fun LanForm.onvifPortNumber(): Int = onvifPort.trim().toInt()

fun validateLanForm(form: LanForm): LanValidation {
    val errors = linkedMapOf<LanField, FieldError>()
    if (form.name.isBlank()) errors[LanField.NAME] = FieldError.REQUIRED
    val host = form.host.trim()
    when {
        host.isEmpty() -> errors[LanField.HOST] = FieldError.REQUIRED
        !isValidHost(host) -> errors[LanField.HOST] = FieldError.INVALID_HOST
    }
    if (!isValidPort(form.rtspPort)) errors[LanField.RTSP_PORT] = FieldError.INVALID_PORT
    if (!isValidPort(form.onvifPort)) errors[LanField.ONVIF_PORT] = FieldError.INVALID_PORT
    return LanValidation(errors)
}

private val NUMERIC_DOTTED = Regex("^[0-9]+(\\.[0-9]+)*$")
private val HOST_LABEL = Regex("^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$")

/** An IPv4 address or a host name. No scheme, port, path or spaces. */
internal fun isValidHost(host: String): Boolean {
    if (host.length > 253) return false
    if (NUMERIC_DOTTED.matches(host)) {
        val parts = host.split('.')
        return parts.size == 4 && parts.all { it.length <= 3 && it.toInt() in 0..255 }
    }
    return host.split('.').all { HOST_LABEL.matches(it) }
}

internal fun isValidPort(text: String): Boolean {
    val t = text.trim()
    if (t.isEmpty() || t.length > 5 || !t.all { it in '0'..'9' }) return false
    return t.toInt() in 1..65535
}