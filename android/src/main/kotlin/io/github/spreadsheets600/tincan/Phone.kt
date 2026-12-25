package io.github.spreadsheets600.tincan

import android.Manifest
import android.app.Activity
import android.app.DownloadManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.util.Log
import android.view.WindowManager
import java.io.File
import java.io.IOException
import kotlin.concurrent.thread

object Phone {
    const val NEWS = "news"
    const val CONNECTION = "connection"
    private var multicast: WifiManager.MulticastLock? = null

    @JvmStatic
    fun ask(activity: Activity, method: String, message: String): String {
        when (method) {
            "start" -> return start(activity)
            "record" -> return if (may(activity, Manifest.permission.RECORD_AUDIO)) "yes" else ""
            "notify" -> message.split("\n", limit = 3).let { (tag, title, body) -> notify(activity, tag, title, body) }
            "show" -> show(activity, message.split("\n"))
            "file" -> openFile(activity, File(message))
            "install" -> install(activity.applicationContext, File(message))
            "open" -> openLink(activity, message)
            "turn" -> activity.runOnUiThread {
                activity.requestedOrientation =
                    if (message == "wide") ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                    else ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            }
            "stay" -> message.split("\n", limit = 3).let { (call, watching, people) ->
                activity.runOnUiThread { stay(activity, call.isNotEmpty(), watching.isNotEmpty(), people) }
            }
        }
        return ""
    }

    private fun start(activity: Activity): String {
        val wifi = activity.applicationContext.getSystemService(WifiManager::class.java)
        multicast = wifi?.createMulticastLock("tincan")?.apply { acquire() }
        activity.getSystemService(NotificationManager::class.java).createNotificationChannels(
            listOf(
                NotificationChannel(NEWS, activity.getString(R.string.news), NotificationManager.IMPORTANCE_HIGH),
                NotificationChannel(CONNECTION, activity.getString(R.string.connection), NotificationManager.IMPORTANCE_LOW),
            ),
        )
        val old = System.currentTimeMillis() - 7L * 24 * 60 * 60 * 1000
        activity.cacheDir
            .listFiles { file -> file.name.startsWith("gpui-import-") && file.lastModified() < old }
            ?.forEach { it.deleteRecursively() }
        return Build.MODEL
    }

    private fun may(activity: Activity, permission: String): Boolean {
        val granted = activity.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
        if (!granted) activity.runOnUiThread { activity.requestPermissions(arrayOf(permission), 1) }
        return granted
    }

    private fun show(context: Context, paths: List<String>) {
        val application = context.applicationContext
        thread {
            val files = paths.flatMap { File(it).walkTopDown().filter(File::isFile).map(File::getCanonicalPath) }
            if (files.isNotEmpty()) MediaScannerConnection.scanFile(application, files.toTypedArray(), null, null)
        }
    }

    private fun openFile(activity: Activity, file: File) {
        if (!file.isFile) return openDownloads(activity)
        MediaScannerConnection.scanFile(activity.applicationContext, arrayOf(file.canonicalPath), null) { _, found ->
            activity.runOnUiThread { if (found == null) openDownloads(activity) else view(activity, found) }
        }
    }

    private fun view(activity: Activity, found: Uri) {
        val view = Intent(Intent.ACTION_VIEW)
            .setDataAndType(found, activity.contentResolver.getType(found))
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        try {
            activity.startActivity(view)
        } catch (error: RuntimeException) {
            Log.w("tincan", "nothing opens this file", error)
            openDownloads(activity)
        }
    }

    private fun openDownloads(activity: Activity) {
        try {
            activity.startActivity(Intent(DownloadManager.ACTION_VIEW_DOWNLOADS))
        } catch (error: ActivityNotFoundException) {
            Log.w("tincan", "nothing shows downloads", error)
        }
    }

    private fun install(context: Context, apk: File) {
        thread {
            try {
                val installer = context.packageManager.packageInstaller
                val about = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
                about.setAppPackageName(context.packageName)
                installer.openSession(installer.createSession(about)).use { session ->
                    session.openWrite("tincan", 0, apk.length()).use { written ->
                        apk.inputStream().use { it.copyTo(written) }
                        session.fsync(written)
                    }
                    session.commit(Installed.sender(context))
                }
            } catch (error: IOException) {
                Installed.failed(context, error.message)
            } catch (error: RuntimeException) {
                Installed.failed(context, error.message)
            }
            apk.delete()
        }
    }

    private fun openLink(activity: Activity, link: String) {
        val address = Uri.parse(link)
        if (address.scheme != "https" && address.scheme != "http") return
        try {
            activity.startActivity(Intent(Intent.ACTION_VIEW, address))
        } catch (error: ActivityNotFoundException) {
            Log.w("tincan", "nothing opens links", error)
        }
    }

    private fun stay(activity: Activity, call: Boolean, watching: Boolean, people: String) {
        val awake = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        if (watching) activity.window.addFlags(awake) else activity.window.clearFlags(awake)
        if (people.isNotEmpty() && Build.VERSION.SDK_INT >= 33) may(activity, Manifest.permission.POST_NOTIFICATIONS)
        Connected.stay(activity, call, people)
    }

    private fun notify(context: Context, tag: String, title: String, body: String) {
        val about = notification(context, NEWS).setContentTitle(title).setAutoCancel(true)
        if (body.isNotEmpty()) about.setContentText(body).setStyle(Notification.BigTextStyle().bigText(body))
        context.getSystemService(NotificationManager::class.java).notify(tag, 2, about.build())
    }

    fun notification(context: Context, channel: String): Notification.Builder {
        val open = context.packageManager.getLaunchIntentForPackage(context.packageName)
        return Notification.Builder(context, channel)
            .setSmallIcon(R.drawable.notification)
            .setColor(context.getColor(R.color.thread))
            .setContentIntent(open?.let { PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE) })
    }
}
