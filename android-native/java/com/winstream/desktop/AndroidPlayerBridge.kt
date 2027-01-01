package com.winstream.desktop

import android.content.Intent
import android.net.Uri
import android.webkit.JavascriptInterface
import android.widget.Toast
import org.json.JSONObject

class AndroidPlayerBridge(private val activity: MainActivity) {

  @JavascriptInterface
  fun isAvailable(): Boolean = true

  @JavascriptInterface
  fun play(payloadJson: String) {
    activity.launchNativePlayer(payloadJson)
  }

  @JavascriptInterface
  fun deliverEpisodePayload(requestId: String, ok: Boolean, payloadJson: String) {
    MainActivity.onEpisodePayloadDelivered(requestId, ok, payloadJson)
  }

  @JavascriptInterface
  fun openExternal(url: String, title: String, mimeType: String): Boolean {
    return openExternalWithHeaders(url, title, mimeType, "")
  }

  @JavascriptInterface
  fun openExternalWithHeaders(
    url: String,
    title: String,
    mimeType: String,
    headersJson: String,
  ): Boolean {
    if (url.isBlank()) return false
    val resolvedMime = mimeType.ifBlank { "video/*" }
    val headerPairs = mutableListOf<String>()
    if (headersJson.isNotBlank()) {
      runCatching {
        val obj = JSONObject(headersJson)
        val keys = obj.keys()
        while (keys.hasNext()) {
          val k = keys.next().trim()
          val v = obj.optString(k, "").trim()
          if (k.isNotEmpty() && v.isNotEmpty()) {
            headerPairs.add(k)
            headerPairs.add(v)
          }
        }
      }
    }
    activity.runOnUiThread {
      try {
        val viewIntent = Intent(Intent.ACTION_VIEW).apply {
          setDataAndType(Uri.parse(url), resolvedMime)
          if (title.isNotBlank()) {
            putExtra("title", title)
          }
          if (headerPairs.isNotEmpty()) {
            putExtra("headers", headerPairs.toTypedArray())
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
