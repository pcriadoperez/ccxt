package com.ccxt.phone

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.KeyguardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.SystemClock
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.WindowInsets
import android.webkit.RenderProcessGoneDetail
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.FrameLayout
import android.window.OnBackInvokedDispatcher
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import com.journeyapps.barcodescanner.CaptureActivity
import computer.iroh.IrohAndroid
import kotlin.coroutines.resume
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import org.json.JSONObject

/**
 * Shows the interface that the desktop app has too, and does for it what a web page cannot:
 * the encrypted line, the key store, the camera and the fingerprint. The other half is src/phone/bridge.ts.
 */
class Main : Activity() {
    private val scope = MainScope()
    private val computer by lazy { Saved(this, "computer") }
    private val line by lazy { Line(scope, Saved(this, "key"), { tell("text", it) }, { why -> scope.launch { tell("closed", why) } }) }
    private val updates by lazy { Updates(this, scope, { intent, done -> open(intent) { _, _ -> done() } }, { state -> scope.launch { tell("update", state) } }) }
    private lateinit var room: FrameLayout
    private lateinit var web: WebView
    private lateinit var cover: FrameLayout
    private lateinit var unlock: Button
    @Volatile private var panels = emptyMap<String, String>()

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        IrohAndroid.installAndroidContext(applicationContext)
        room = FrameLayout(this).apply { setBackgroundColor(getColor(R.color.back)) }
        unlock = Button(this).apply { text = "Unlock"; setOnClickListener { askToUnlock() } }
        cover = FrameLayout(this).apply {
            setBackgroundColor(getColor(R.color.back))
            isClickable = true // nothing below it can be touched
            addView(unlock, FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER))
        }
        setContentView(room)
        // Clear of the camera hole, the system bars and the keyboard.
        room.setOnApplyWindowInsetsListener { view, insets ->
            val taken = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime())
            view.setPadding(taken.left, taken.top, taken.right, taken.bottom)
            WindowInsets.CONSUMED
        }
        // The switcher shows no balances.
        if (Build.VERSION.SDK_INT >= 33) {
            setRecentsScreenshotEnabled(false)
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT) { back() }
        }
        show()
        lock()
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun show() {
        room.removeAllViews()
        web = WebView(this).apply {
            setBackgroundColor(getColor(R.color.back))
            overScrollMode = View.OVER_SCROLL_NEVER
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true // the theme and the desk last looked at
            settings.allowFileAccess = false
            settings.allowContentAccess = true // attachments the person picks
            settings.setGeolocationEnabled(false)
            settings.textZoom = 100
            webViewClient = Pages()
            webChromeClient = Chrome()
        }
        room.addView(web)
        room.addView(cover)
        val needed = listOf(WebViewFeature.WEB_MESSAGE_LISTENER, WebViewFeature.DOCUMENT_START_SCRIPT)
        if (!needed.all(WebViewFeature::isFeatureSupported)) {
            web.loadData("Update Android System WebView in the Play Store, then open this app again.", "text/plain", "utf-8")
            return
        }
        // Answering requests ourselves does not cover WebRTC, which could carry data out of a panel.
        WebViewCompat.addDocumentStartJavaScript(web, "for (const k of ['RTCPeerConnection', 'webkitRTCPeerConnection']) Object.defineProperty(window, k, { value: undefined });", setOf("*"))
        // Only the app's own page gets this. A panel has no origin.
        WebViewCompat.addWebMessageListener(web, "ccxtNative", setOf(APP)) { _, message, origin, isMain, reply ->
            if (isMain && origin.toString() == APP) message.data?.let { heard(JSONObject(it), reply) }
        }
        web.loadUrl("$APP/phone.html")
    }

    /** Everything the interface and the panels load comes from here. Nothing goes to the network. */
    private inner class Pages : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
            val url = request.url
            val name = url.lastPathSegment.orEmpty()
            return when ("${url.scheme}://${url.host}") {
                APP -> if (name == "start.js") answer(start().toByteArray(), "text/javascript", APP_RULES)
                    else answer(runCatching { assets.open("ui/$name").use { it.readBytes() } }.getOrNull(), TYPES[name.substringAfterLast('.')] ?: "application/octet-stream", APP_RULES)
                PANEL -> answer(panels[name]?.toByteArray(), "text/html", PANEL_RULES)
                else -> answer(null, "text/plain", PANEL_RULES)
            }
        }
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url
            if (!request.isForMainFrame) return "${url.scheme}://${url.host}" != PANEL
            if (url.scheme == "https" && url.host != "ui.ccxt.invalid" && request.hasGesture()) runCatching { startActivity(Intent(Intent.ACTION_VIEW, url).addCategory(Intent.CATEGORY_BROWSABLE)) }
            return true
        }
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            line.close()
            view.destroy()
            show()
            return true
        }
    }
    private fun answer(data: ByteArray?, type: String, rules: String) = WebResourceResponse(
        type, "utf-8", if (data == null) 404 else 200, if (data == null) "Not found" else "OK",
        mapOf("Content-Security-Policy" to rules, "Cache-Control" to "no-store", "Access-Control-Allow-Origin" to APP), (data ?: ByteArray(0)).inputStream(),
    )

    /** What the interface has to know first, and the same way to ask that the iPhone has. */
    private fun start(): String {
        val values = JSONObject().put("name", Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL)
            .put("computer", computer.read()?.decodeToString()).put("platform", "android").put("panels", "$PANEL/")
        return """
            window.phoneStart = $values;
            (() => {
              let next = 1;
              const asked = new Map();
              ccxtNative.onmessage = (e) => { const m = JSON.parse(e.data), a = asked.get(m.id); asked.delete(m.id); m.error === undefined ? a.resolve(m.result) : a.reject(new Error(m.error)); };
              window.webkit = { messageHandlers: { native: { postMessage: (m) => new Promise((resolve, reject) => { const id = next++; asked.set(id, { resolve, reject }); ccxtNative.postMessage(JSON.stringify({ ...m, id })); }) } } };
            })();
        """.trimIndent()
    }

    // What the interface asks for

    private fun heard(ask: JSONObject, reply: JavaScriptReplyProxy) {
        scope.launch {
            val answer = JSONObject().put("id", ask.getInt("id"))
            try { answer.put("result", work(ask)) } catch (e: Exception) { answer.put("error", e.message ?: "It did not work") }
            reply.postMessage(answer.toString())
        }
    }
    private suspend fun work(ask: JSONObject): Any? {
        when (ask.getString("op")) {
            "connect" -> line.connect(ask.getString("ticket"))
            "send" -> line.send(ask.getString("text"))
            "close" -> line.close()
            "panels" -> panels = ask.getJSONObject("panels").let { all -> all.keys().asSequence().associateWith(all::getString) }
            "save" -> computer.write(if (ask.isNull("computer")) null else ask.getString("computer").toByteArray())
            "scan" -> return scan()
            "update" -> {
                when (ask.optString("action")) { "check" -> updates.check(true); "restart" -> updates.install(); else -> updates.check() }
                return updates.state
            }
            "confirm" -> {
                if (!getSystemService(KeyguardManager::class.java).isDeviceSecure) throw Problem("Set a screen lock on this phone first. Real money needs it.")
                return prove(ask.getString("reason"))
            }
            else -> throw Problem("Unknown request")
        }
        return null
    }

    /** The answer keeps a fast computer from flooding a slow phone. */
    private suspend fun tell(what: String, text: String? = null) = suspendCancellableCoroutine { done ->
        web.evaluateJavascript("window.phoneNative?.$what(${text?.let(JSONObject::quote).orEmpty()}); true") { if (done.isActive) done.resume(Unit) }
    }

    private fun back() {
        if (cover.visibility != View.VISIBLE) web.evaluateJavascript("Boolean(window.phoneNative?.back())") { if (it != "true") moveTaskToBack(true) } else moveTaskToBack(true)
    }
    @Deprecated("Android 12 and older")
    override fun onBackPressed() = back()

    // Other screens: the camera, the file picker, the fingerprint. While one is up the app is not asleep.

    private var elsewhere = 0
    private var next = 1
    private val waiting = mutableMapOf<Int, (Int, Intent?) -> Unit>()
    private var allowed: ((Boolean) -> Unit)? = null

    private fun open(intent: Intent, then: (Int, Intent?) -> Unit) {
        elsewhere++
        val id = next++
        waiting[id] = then
        @Suppress("DEPRECATION")
        try { startActivityForResult(intent, id) } catch (e: Exception) { elsewhere--; waiting.remove(id); then(RESULT_CANCELED, null) }
    }
    @Deprecated("The replacement needs a library")
    override fun onActivityResult(id: Int, result: Int, data: Intent?) {
        elsewhere--
        waiting.remove(id)?.invoke(result, data)
    }
    override fun onRequestPermissionsResult(id: Int, names: Array<String>, results: IntArray) {
        elsewhere--
        allowed?.invoke(results.firstOrNull() == PackageManager.PERMISSION_GRANTED)
        allowed = null
    }

    /** The text of the code, or nothing when the person closes the camera. */
    private suspend fun scan(): String {
        if (!packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) throw Problem("There is no camera here. Paste the code instead.")
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            val yes = suspendCancellableCoroutine { done ->
                elsewhere++
                allowed = { done.resume(it) }
                requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
            }
            if (!yes) throw Problem("This app may not use the camera. Allow it in the phone's Settings, or paste the code instead.")
        }
        val camera = Intent(this, CaptureActivity::class.java).setAction("com.google.zxing.client.android.SCAN")
            .putExtra("SCAN_FORMATS", "QR_CODE").putExtra("PROMPT_MESSAGE", "Point at the code on your computer").putExtra("BEEP_ENABLED", false)
        return suspendCancellableCoroutine { done -> open(camera) { _, data -> done.resume(data?.getStringExtra("SCAN_RESULT").orEmpty()) } }
    }

    private inner class Chrome : WebChromeClient() {
        override fun onShowFileChooser(view: WebView, picked: ValueCallback<Array<Uri>>, asked: FileChooserParams): Boolean {
            open(asked.createIntent().putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)) { result, data ->
                val several = data?.clipData?.let { clip -> Array(clip.itemCount) { clip.getItemAt(it).uri } }
                picked.onReceiveValue(several ?: FileChooserParams.parseResult(result, data))
            }
            return true
        }
    }

    // Who holds the phone

    private suspend fun prove(reason: String): Boolean = suspendCancellableCoroutine { done ->
        elsewhere++
        fun end(yes: Boolean) { if (done.isActive) { elsewhere--; done.resume(yes) } }
        BiometricPrompt.Builder(this).setTitle(reason).setAllowedAuthenticators(BIOMETRIC_STRONG or DEVICE_CREDENTIAL).build()
            .authenticate(CancellationSignal(), mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = end(true)
                override fun onAuthenticationError(code: Int, text: CharSequence) = end(false)
            })
    }

    private var locked = false
    private var asking = false
    private fun lock() {
        // Without a computer there is nothing to protect, and without a screen lock nothing to protect it with.
        locked = computer.read() != null && getSystemService(KeyguardManager::class.java).isDeviceSecure
        cover.visibility = if (locked) View.VISIBLE else View.GONE
        unlock.visibility = View.VISIBLE
        web.importantForAccessibility = if (locked) View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS else View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
    }
    private fun askToUnlock() {
        if (asking) return
        asking = true
        scope.launch {
            if (prove("Open your workspace")) {
                locked = false
                cover.visibility = View.GONE
                web.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
            }
            asking = false
        }
    }

    // Asleep and awake

    private var asleepSince = 0L
    override fun onStop() {
        super.onStop()
        if (elsewhere > 0) return
        asleepSince = SystemClock.elapsedRealtime()
        cover.visibility = View.VISIBLE
        unlock.visibility = View.GONE
        scope.launch {
            tell("sleep")
            line.sleep()
        }
    }
    override fun onStart() {
        super.onStart()
        if (asleepSince == 0L) return
        val away = SystemClock.elapsedRealtime() - asleepSince
        asleepSince = 0
        if (away > 60_000 || locked) lock() else cover.visibility = View.GONE
        scope.launch { tell("wake") }
        updates.check()
    }
    override fun onResume() {
        super.onResume()
        if (locked) askToUnlock()
    }
    override fun onDestroy() {
        line.close()
        updates.close()
        scope.cancel()
        web.destroy()
        super.onDestroy()
    }

    private companion object {
        /** ".invalid" names can never exist, so a mistake here cannot reach anyone. */
        const val APP = "https://ui.ccxt.invalid"
        const val PANEL = "https://panel.ccxt.invalid"
        const val APP_RULES = "default-src 'none'; script-src $APP; style-src $APP 'unsafe-inline'; font-src $APP; img-src $APP data: blob:; frame-src $PANEL; connect-src 'none'; base-uri 'none'; form-action 'none'"
        /** The same rules as PANEL_CSP in src/main/panel.ts. */
        const val PANEL_RULES = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'"
        val TYPES = mapOf("html" to "text/html", "js" to "text/javascript", "css" to "text/css", "woff2" to "font/woff2")
    }
}
