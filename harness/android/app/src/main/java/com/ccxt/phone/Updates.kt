package com.ccxt.phone

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import android.util.Base64
import computer.iroh.EndpointId
import computer.iroh.Signature
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * Finds new versions in the feed the desktop app uses too, and hands them to Android's installer, which asks the person.
 * The feed has to be signed with the release key, and Android itself refuses an app that another key signed.
 * The state is the UpdateState of src/shared/release.ts, except that "ready" means ready to download.
 */
class Updates(private val app: Activity, private val scope: CoroutineScope, private val ask: (Intent, () -> Unit) -> Unit, private val changed: (String) -> Unit) {
    private val mine = app.packageManager.getPackageInfo(app.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
    var state: JSONObject = JSONObject().put("phase", "off").put("auto", true)
        private set
    private var file: JSONObject? = null
    private var busy = false
    private var looked = 0L

    init {
        // A copy signed with a test key could not install a release, so it does not look for one.
        val signers = mine.signingInfo?.apkContentsSigners.orEmpty().map { sha256().digest(it.toByteArray()).hex() }
        if (BuildConfig.FEED.isNotEmpty() && signers == listOf(BuildConfig.CERTIFICATE)) state.put("phase", "current")
        heard = ::answered
    }
    fun close() { heard = null }

    private fun set(phase: String, text: String? = null, percent: Int? = null) {
        state = JSONObject(state.toString()).put("phase", phase).put("text", text).put("percent", percent)
        changed(state.toString())
    }

    /** At the start, when the app comes back after hours, and when the person asks. */
    fun check(now: Boolean = false) {
        if (busy || state["phase"] == "off" || !now && looked != 0L && SystemClock.elapsedRealtime() - looked < EVERY) return
        looked = SystemClock.elapsedRealtime()
        run("checking") {
            val text = withContext(Dispatchers.IO) { feed() }
            val m = text?.let(::read)
            state.put("checked", System.currentTimeMillis())
            file = m?.takeIf { number(it.getString("version")) > mine.longVersionCode }?.getJSONObject("files")?.optJSONObject("android")
            if (file == null) set("current") else {
                state.put("version", m!!.getString("version")).put("notes", m.optString("notes")).put("size", file!!.getLong("size"))
                set("ready")
            }
        }
    }

    fun install() {
        val file = this.file ?: return
        if (busy) return
        run("downloading") {
            val apk = withContext(Dispatchers.IO) { download(file) }
            set("downloading", percent = 100)
            withContext(Dispatchers.IO) { hand(apk) }
        }
    }

    private fun run(phase: String, work: suspend () -> Unit) {
        busy = true
        set(phase)
        scope.launch {
            try { work() } catch (e: Exception) {
                set("failed", if (e is IOException) "Could not reach the update server. Try again later." else e.message ?: "The update did not work")
            }
            busy = false
        }
    }

    private fun open(url: String) = (URL(url).openConnection() as HttpURLConnection).apply { connectTimeout = 20_000; readTimeout = 30_000; useCaches = false }

    private fun feed(): String? {
        val line = open(BuildConfig.FEED)
        try {
            if (line.responseCode == 404) return null // nothing has been released yet
            if (line.responseCode != 200) throw Problem("The update server answered ${line.responseCode}")
            val out = ByteArrayOutputStream()
            line.inputStream.use { from ->
                val part = ByteArray(16_384)
                while (true) {
                    val n = from.read(part)
                    if (n < 0) break
                    out.write(part, 0, n)
                    if (out.size() > 1_000_000) throw Problem("The update has a wrong size")
                }
            }
            return out.toString("utf-8")
        } finally { line.disconnect() }
    }

    /** Refuses anything the release key did not sign. */
    private fun read(text: String): JSONObject {
        val manifest = runCatching {
            val all = JSONObject(text)
            val signed = all.getString("manifest")
            // The key is the last 32 bytes of its usual wrapping. iroh checks it, because older Androids do not know this kind.
            val key = Base64.decode(BuildConfig.PUBLIC_KEY, Base64.DEFAULT).takeLast(32).toByteArray()
            EndpointId.fromBytes(key).use { id -> Signature.fromBytes(Base64.decode(all.getString("signature"), Base64.DEFAULT)).use { id.verify(signed.toByteArray(), it) } }
            signed
        }.getOrElse { throw Problem("The update is not signed with the right key, so it was refused") }
        return JSONObject(manifest).also { if (!Regex("""\d{1,3}\.\d{1,3}\.\d{1,3}""").matches(it.getString("version"))) throw Problem("The update has no valid version") }
    }

    private suspend fun download(file: JSONObject): File {
        val url = file.getString("url")
        val size = file.getLong("size")
        val (from, to) = listOf(URL(BuildConfig.FEED), URL(url)).map { "${it.protocol}://${it.authority}" }
        if (from != to) throw Problem("The update points to another site, so it was refused")
        if (size !in 1..MAX_BYTES) throw Problem("The update has a wrong size")
        val apk = File(app.cacheDir, "update.apk")
        if (apk.length() == size && hash(apk) == file.getString("sha256")) return apk
        val line = open(url)
        try {
            if (line.responseCode != 200) throw Problem("The download answered ${line.responseCode}")
            var done = 0L
            var shown = -1
            line.inputStream.use { input -> apk.outputStream().use { out ->
                val part = ByteArray(65_536)
                while (true) {
                    val n = input.read(part)
                    if (n < 0) break
                    done += n
                    if (done > size) throw Problem("The download is larger than announced")
                    out.write(part, 0, n)
                    val percent = (done * 100 / size).toInt()
                    if (percent != shown) { shown = percent; withContext(Dispatchers.Main) { set("downloading", percent = percent) } }
                }
            } }
        } finally { line.disconnect() }
        if (hash(apk) != file.getString("sha256")) {
            apk.delete()
            throw Problem("The download does not match its fingerprint, so it was thrown away")
        }
        return apk
    }
    private fun hash(apk: File) = sha256().also { sum ->
        apk.inputStream().use { from -> val part = ByteArray(65_536); while (true) { val n = from.read(part); if (n < 0) break; sum.update(part, 0, n) } }
    }.digest().hex()

    private fun hand(apk: File) {
        val installer = app.packageManager.packageInstaller
        installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
        val id = installer.createSession(PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply { setAppPackageName(app.packageName); setSize(apk.length()) })
        installer.openSession(id).use { session ->
            session.openWrite("app", 0, apk.length()).use { out -> apk.inputStream().use { it.copyTo(out) }; session.fsync(out) }
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0 // the installer adds its answer
            session.commit(PendingIntent.getBroadcast(app, id, Intent(app, Answer::class.java), flags).intentSender)
        }
    }

    private fun answered(answer: Intent) {
        when (answer.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION") val question = answer.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
                // Some versions say nothing when the person touches beside the question.
                ask(question) { if (state["phase"] == "downloading") set("ready") }
            }
            PackageInstaller.STATUS_SUCCESS -> Unit // Android has already replaced this app
            PackageInstaller.STATUS_FAILURE_ABORTED -> set("ready")
            PackageInstaller.STATUS_FAILURE_STORAGE -> set("failed", "There is not enough space on this phone.")
            else -> set("failed", "Android did not install it: ${answer.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "no reason given"}")
        }
    }

    /** Only the system can reach this, through the ticket given to the installer. */
    class Answer : BroadcastReceiver() {
        override fun onReceive(context: Context, answer: Intent) { heard?.invoke(answer) }
    }

    private companion object {
        const val EVERY = 6 * 3_600_000L
        const val MAX_BYTES = 500_000_000L
        var heard: ((Intent) -> Unit)? = null
        fun sha256(): MessageDigest = MessageDigest.getInstance("SHA-256")
        fun ByteArray.hex() = joinToString("") { "%02x".format(it) }
        /** As in build.gradle.kts. */
        fun number(version: String) = version.split(".").fold(0L) { n, part -> n * 1000 + part.toLong() }
    }
}
