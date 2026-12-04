package app.peeper.mobile.engine

import android.content.Context
import android.net.wifi.WifiManager

/** Runs [block] with the Wi-Fi multicast lock held; ONVIF discovery receives nothing without it. */
internal inline fun <T> Context.withMulticastLock(block: () -> T): T {
    val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    val lock = wifi?.createMulticastLock("peeper-discovery")?.apply {
        setReferenceCounted(false)
        acquire()
    }
    try {
        return block()
    } finally {
        lock?.release()
    }
}
