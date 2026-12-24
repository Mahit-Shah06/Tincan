package io.github.spreadsheets600.tincan

import android.Manifest
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.os.PowerManager
import android.util.Log

class Connected : Service() {
    private var awake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        running = this
        show()
        if (people.isEmpty()) {
            stopSelf()
        } else if (awake == null) {
            val power = getSystemService(PowerManager::class.java)
            awake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tincan:connected").apply { acquire() }
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        awake?.release()
        if (running === this) running = null
    }

    private fun show() {
        val text = getString(if (call) R.string.on_a_call else R.string.connected_to, people)
        val about = Phone.notification(this, Phone.CONNECTION).setContentTitle(text).setOngoing(true).build()
        val plain = ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
        val hears = call && checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        try {
            startForeground(1, about, if (hears) plain or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else plain)
        } catch (error: RuntimeException) {
            Log.w("tincan", "the microphone stays off in the background", error)
            startForeground(1, about, plain)
        }
    }

    companion object {
        private var running: Connected? = null
        private var call = false
        private var people = ""

        fun stay(context: Context, call: Boolean, people: String) {
            this.call = call
            this.people = people
            val service = running
            when {
                service != null && people.isEmpty() -> {
                    running = null
                    service.stopSelf()
                }
                service != null -> service.show()
                people.isNotEmpty() -> try {
                    context.startForegroundService(Intent(context, Connected::class.java))
                } catch (error: IllegalStateException) {
                    Log.w("tincan", "the connection may end in the background", error)
                }
            }
        }
    }
}
