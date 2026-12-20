package com.winstream.desktop

import android.content.Intent
import android.net.Uri
import android.webkit.JavascriptInterface
import android.widget.Toast

class AndroidPlayerBridge(private val activity: MainActivity) {

  @JavascriptInterface
  fun isAvailable(): Boolean = true

  @JavascriptInterface
  fun play(payloadJson: String) {
    activity.launchNativePlayer(payloadJson)
  }

  @JavascriptInterface
  fun openExternal(url: String, title: String, mimeType: String): Boolean {
    if (url.isBlank()) return false
    val resolvedMime = mimeType.ifBlank { "video/*" }
    activity.runOnUiThread {
      try {
        val viewIntent = Intent(Intent.ACTION_VIEW).apply {
          setDataAndType(Uri.parse(url), resolvedMime)
          if (title.isNotBlank()) {
            putExtra("title", title)
          }
          addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        val chooser = Intent.createChooser(viewIntent, "Open stream in...")
        activity.startActivity(chooser)
      } catch (_: Exception) {
        Toast.makeText(
          activity,
          "No compatible external video player found (install VLC, mpv-android, or MX Player).",
          Toast.LENGTH_LONG
        ).show()
      }
    }
    return true
  }
}
