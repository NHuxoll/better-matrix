package chat.bettermatrix.selfupdate

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/** A FileProvider of its own, so it never clashes with another library's. */
class UpdateFileProvider : FileProvider()

/**
 * Installs a newer build of the app: downloads an APK into the cache, checks its SHA-256 when one
 * is known, and opens the system's installer on it. Android itself refuses an APK signed with a
 * different key or with a lower versionCode, so a bad download can't replace the app.
 */
class SelfUpdateModule : Module() {
  private val context: Context
    get() = requireNotNull(appContext.reactContext) { "no React context" }.applicationContext

  override fun definition() = ModuleDefinition {
    Name("SelfUpdate")

    Events("onProgress")

    Function("installedVersion") {
      val info = context.packageManager.getPackageInfo(context.packageName, 0)
      val code = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else @Suppress("DEPRECATION") info.versionCode.toLong()
      mapOf("name" to (info.versionName ?: ""), "code" to code.toDouble())
    }

    /** Whether the user allowed this app to install apps ("Install unknown apps"). */
    Function("canInstall") {
      Build.VERSION.SDK_INT < 26 || context.packageManager.canRequestPackageInstalls()
    }

    /** Opens the "Install unknown apps" switch for this app. */
    Function("openInstallSettings") {
      val intent = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      context.startActivity(intent)
    }

    /** Downloads `url` (checked against `sha256` when given) and opens the installer on it. */
    AsyncFunction("downloadAndInstall") { url: String, sha256: String? ->
      val dir = File(context.cacheDir, "updates").apply { mkdirs() }
      dir.listFiles()?.forEach { it.delete() }
      val apk = File(dir, "update.apk")
      download(url, apk)
      if (!sha256.isNullOrBlank()) {
        val actual = digest(apk)
        if (!actual.equals(sha256.trim(), ignoreCase = true)) {
          apk.delete()
          throw CodedException("ERR_CHECKSUM", "The download's SHA-256 doesn't match the release ($actual)", null)
        }
      }
      val uri = FileProvider.getUriForFile(context, "${context.packageName}.selfupdate", apk)
      val intent = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, "application/vnd.android.package-archive")
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
      context.startActivity(intent)
    }
  }

  private fun download(url: String, target: File) {
    var location = URL(url)
    // GitHub's asset links redirect to another host, which HttpURLConnection won't follow alone.
    repeat(6) {
      val connection = location.openConnection() as HttpURLConnection
      connection.instanceFollowRedirects = false
      connection.connectTimeout = 20_000
      connection.readTimeout = 60_000
      connection.setRequestProperty("Accept", "application/octet-stream")
      connection.setRequestProperty("User-Agent", "better-matrix-android-updater")
      try {
        val status = connection.responseCode
        if (status in 300..399) {
          location = URL(location, connection.getHeaderField("Location"))
          return@repeat
        }
        if (status != 200) throw CodedException("ERR_DOWNLOAD", "Download failed: HTTP $status", null)
        val total = connection.contentLengthLong
        var done = 0L
        var lastSent = -1
        connection.inputStream.use { input ->
          target.outputStream().use { output ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
              val n = input.read(buffer)
              if (n < 0) break
              output.write(buffer, 0, n)
              done += n
              val percent = if (total > 0) (done * 100 / total).toInt() else -1
              if (percent != lastSent) {
                lastSent = percent
                sendEvent("onProgress", mapOf("received" to done.toDouble(), "total" to total.toDouble()))
              }
            }
          }
        }
        return
      } finally {
        connection.disconnect()
      }
    }
    throw CodedException("ERR_DOWNLOAD", "Too many redirects", null)
  }

  private fun digest(file: File): String {
    val sha = MessageDigest.getInstance("SHA-256")
    file.inputStream().use { input ->
      val buffer = ByteArray(64 * 1024)
      while (true) {
        val n = input.read(buffer)
        if (n < 0) break
        sha.update(buffer, 0, n)
      }
    }
    return sha.digest().joinToString("") { "%02x".format(it) }
  }
}
