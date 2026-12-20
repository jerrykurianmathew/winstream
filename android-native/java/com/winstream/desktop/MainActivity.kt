package com.winstream.desktop

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.webkit.WebSettings
import android.webkit.WebView
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject

class MainActivity : TauriActivity() {
  private var webViewRef: WebView? = null
  private lateinit var playerLauncher: ActivityResultLauncher<Intent>

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )

    playerLauncher = registerForActivityResult(
      ActivityResultContracts.StartActivityForResult()
    ) { result ->
      val data = result.data
      val payload = JSONObject().apply {
        put("positionSecs", data?.getDoubleExtra(PlayerActivity.RESULT_POSITION_SECS, 0.0) ?: 0.0)
        put("durationSecs", data?.getDoubleExtra(PlayerActivity.RESULT_DURATION_SECS, 0.0) ?: 0.0)
        put("completed", data?.getBooleanExtra(PlayerActivity.RESULT_COMPLETED, false) ?: false)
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

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webViewRef = webView
    webView.settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
    webView.settings.mediaPlaybackRequiresUserGesture = false
    webView.addJavascriptInterface(AndroidPlayerBridge(this), "WinStreamAndroid")
  }

  fun launchNativePlayer(payloadJson: String) {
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
