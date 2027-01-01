package com.winstream.desktop

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.webkit.WebSettings
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.lagradost.cloudstream3.CloudStreamApp
import com.lagradost.cloudstream3.CommonActivity
import org.json.JSONObject
import java.lang.ref.WeakReference
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

class MainActivity : TauriActivity() {

  companion object {
    @Volatile
    private var instanceRef: WeakReference<MainActivity>? = null

    private val requestSeq = AtomicLong(1L)
    private val pendingEpisodeCallbacks = ConcurrentHashMap<String, (Boolean, String) -> Unit>()
    private val prewarmedEpisodePayloads = ConcurrentHashMap<String, String>()

    fun clearPrewarmedPayloads() {
      prewarmedEpisodePayloads.clear()
    }

    fun takePrewarmedPayload(episodeKey: String): String? {
      return prewarmedEpisodePayloads.remove(episodeKey)
    }

    fun prewarmEpisodePayload(episodeKey: String) {
      if (episodeKey.isBlank() || prewarmedEpisodePayloads.containsKey(episodeKey)) return
      requestEpisodePayload(episodeKey) { ok, payload ->
        if (ok && payload.isNotBlank()) {
          prewarmedEpisodePayloads[episodeKey] = payload
        }
      }
    }

    fun requestEpisodePayload(episodeKey: String, onResult: (Boolean, String) -> Unit) {
      val cached = prewarmedEpisodePayloads.remove(episodeKey)
      if (!cached.isNullOrBlank()) {
        onResult(true, cached)
        return
      }
      val act = instanceRef?.get()
      val wv = act?.webViewRef
      if (act == null || wv == null) {
        onResult(false, "WebView unavailable")
        return
      }
      val reqId = "ep_${requestSeq.getAndIncrement()}"
      pendingEpisodeCallbacks[reqId] = onResult
      val idEsc = JSONObject.quote(reqId)
      val keyEsc = JSONObject.quote(episodeKey)
      wv.post {
        wv.evaluateJavascript(
          "if (window.__resolveAndroidEpisodePayload) { window.__resolveAndroidEpisodePayload($idEsc, $keyEsc); } else if (window.WinStreamAndroid && window.WinStreamAndroid.deliverEpisodePayload) { window.WinStreamAndroid.deliverEpisodePayload($idEsc, false, 'unregistered'); }",
          null
        )
      }
    }

    fun onEpisodePayloadDelivered(requestId: String, ok: Boolean, payloadJson: String) {
      val cb = pendingEpisodeCallbacks.remove(requestId) ?: return
      cb(ok, payloadJson)
    }

    fun reportIntermediateEpisodeProgress(
      episodeKey: String,
      positionSecs: Double,
      durationSecs: Double,
      completed: Boolean,
    ) {
      val act = instanceRef?.get() ?: return
      val wv = act.webViewRef ?: return
      val payload = JSONObject().apply {
        put("episodeKey", episodeKey)
        put("positionSecs", positionSecs)
        put("durationSecs", durationSecs)
        put("completed", completed)
      }
      val esc = JSONObject.quote(payload.toString())
      wv.post {
        wv.evaluateJavascript(
          "window.__onAndroidEpisodeProgress && window.__onAndroidEpisodeProgress(JSON.parse($esc));",
          null
        )
      }
    }
  }

  private var webViewRef: WebView? = null
  private lateinit var playerLauncher: ActivityResultLauncher<Intent>
  private lateinit var cloudStreamHost: CloudStreamHost
  private var cloudStreamBridge: CloudStreamBridge? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    instanceRef = WeakReference(this)
    CloudStreamApp.initContext(applicationContext)
    CommonActivity.setActivityInstance(this)
    cloudStreamHost = CloudStreamHost(applicationContext)

    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )

    playerLauncher = registerForActivityResult(
      ActivityResultContracts.StartActivityForResult()
    ) { result ->
      clearPrewarmedPayloads()
      val data = result.data
      val payload = JSONObject().apply {
        put("positionSecs", data?.getDoubleExtra(PlayerActivity.RESULT_POSITION_SECS, 0.0) ?: 0.0)
        put("durationSecs", data?.getDoubleExtra(PlayerActivity.RESULT_DURATION_SECS, 0.0) ?: 0.0)
        put("completed", data?.getBooleanExtra(PlayerActivity.RESULT_COMPLETED, false) ?: false)
        val finalEpKey = data?.getStringExtra(PlayerActivity.RESULT_FINAL_EPISODE_KEY)
        if (!finalEpKey.isNullOrBlank()) {
          put("finalEpisodeKey", finalEpKey)
        } else {
          put("finalEpisodeKey", JSONObject.NULL)
        }
        val nextKey = data?.getStringExtra(PlayerActivity.RESULT_NEXT_EPISODE_KEY)
        if (!nextKey.isNullOrBlank()) {
          put("nextEpisodeKey", nextKey)
        } else {
          put("nextEpisodeKey", JSONObject.NULL)
        }
        val err = data?.getStringExtra(PlayerActivity.RESULT_ERROR)
        if (!err.isNullOrBlank()) {
          put("error", err)
        } else {
          put("error", JSONObject.NULL)
        }
      }
      dispatchPlayerResult(payload.toString())
    }

    super.onCreate(savedInstanceState)

    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          val wv = webViewRef
          if (wv == null) {
            isEnabled = false
            finish()
            return
          }
          wv.evaluateJavascript(
            "(function(){ try { return (window.__handleAndroidBack && window.__handleAndroidBack()) ? 'true' : 'false'; } catch(e) { return 'false'; } })()"
          ) { rawResult ->
            val consumed = rawResult != null &&
              rawResult.trim().trim('"').equals("true", ignoreCase = true)
            if (!consumed) {
              if (wv.canGoBack()) {
                wv.goBack()
              } else {
                finish()
              }
            }
          }
        }
      }
    )

    val contentView = findViewById<View>(android.R.id.content)
    contentView.setBackgroundColor(Color.parseColor("#09090b"))
    ViewCompat.setOnApplyWindowInsetsListener(contentView) { view, windowInsets ->
      val insets = windowInsets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(insets.left, insets.top, insets.right, insets.bottom)
      WindowInsetsCompat.CONSUMED
    }
    ViewCompat.requestApplyInsets(contentView)
  }

  override fun onResume() {
    super.onResume()
    instanceRef = WeakReference(this)
    CommonActivity.setActivityInstance(this)
  }

  override fun onDestroy() {
    clearPrewarmedPayloads()
    pendingEpisodeCallbacks.clear()
    cloudStreamBridge?.destroy()
    cloudStreamBridge = null
    if (::cloudStreamHost.isInitialized) {
      cloudStreamHost.close()
    }
    super.onDestroy()
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webViewRef = webView
    webView.settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
    webView.settings.mediaPlaybackRequiresUserGesture = false
    webView.addJavascriptInterface(AndroidPlayerBridge(this), "WinStreamAndroid")
    val bridge = CloudStreamBridge(this, cloudStreamHost)
    cloudStreamBridge = bridge
    webView.addJavascriptInterface(bridge, "WinStreamCloudStream")
  }

  fun dispatchCloudStreamResult(callId: String, ok: Boolean, payload: String) {
    val wv = webViewRef ?: return
    val idEsc = JSONObject.quote(callId)
    val payloadEsc = JSONObject.quote(payload)
    wv.post {
      wv.evaluateJavascript(
        "window.__onCs3Result && window.__onCs3Result($idEsc, $ok, $payloadEsc);",
        null
      )
    }
  }

  fun dispatchCloudStreamProgress(callId: String, payload: String) {
    val wv = webViewRef ?: return
    val idEsc = JSONObject.quote(callId)
    val payloadEsc = JSONObject.quote(payload)
    wv.post {
      wv.evaluateJavascript(
        "window.__onCs3Progress && window.__onCs3Progress($idEsc, $payloadEsc);",
        null
      )
    }
  }

  fun launchNativePlayer(payloadJson: String) {
    clearPrewarmedPayloads()
    runOnUiThread {
      try {
        val intent = Intent(this, PlayerActivity::class.java).apply {
          putExtra(PlayerActivity.EXTRA_PAYLOAD_JSON, payloadJson)
        }
        playerLauncher.launch(intent)
      } catch (e: Exception) {
        val errPayload = JSONObject().apply {
          put("positionSecs", 0.0)
          put("durationSecs", 0.0)
          put("completed", false)
          put("nextEpisodeKey", JSONObject.NULL)
          put("error", e.message ?: "Failed to launch native ExoPlayer")
        }
        dispatchPlayerResult(errPayload.toString())
      }
    }
  }

  private fun dispatchPlayerResult(jsonStr: String) {
    val wv = webViewRef ?: return
    val escaped = JSONObject.quote(jsonStr)
    wv.post {
      wv.evaluateJavascript(
        "window.__onAndroidPlayerResult && window.__onAndroidPlayerResult(JSON.parse($escaped));",
        null
      )
    }
  }
}
