package dev.odest.some.download

import android.content.Context
import android.net.wifi.WifiManager
import android.os.PowerManager
import kotlin.time.Duration.Companion.hours

/** Keeps the processor and the Wi-Fi from sleeping with the screen, for what [tag] stands for. */
internal class KeepAwake(context: Context, tag: String) {

    private val processor = context.getSystemService(PowerManager::class.java)
        ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "some:$tag")
        ?.apply { setReferenceCounted(false) }

    // The mode that came after it only counts while the screen is on.
    @Suppress("DEPRECATION")
    private val wifi = context.applicationContext.getSystemService(WifiManager::class.java)
        ?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "some:$tag")
        ?.apply { setReferenceCounted(false) }

    fun hold() {
        if (processor?.isHeld == true) return
        // Lets go by itself, should anything keep its service from it.
        processor?.acquire(LongestTime.inWholeMilliseconds)
        wifi?.acquire()
    }

    fun release() {
        processor?.takeIf { it.isHeld }?.release()
        wifi?.takeIf { it.isHeld }?.release()
    }

    private companion object {
        val LongestTime = 12.hours
    }
}
