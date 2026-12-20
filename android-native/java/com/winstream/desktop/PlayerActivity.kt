package com.winstream.desktop

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.KeyEvent
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.annotation.OptIn
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector
import androidx.media3.ui.PlayerView
import org.json.JSONArray
import org.json.JSONObject

data class NativeSubtitle(
  val url: String,
  val label: String,
  val lang: String,
)

data class NativeSource(
  val url: String,
  val label: String,
  val quality: String,
  val streamType: String,
  val headers: Map<String, String>,
  val subtitles: List<NativeSubtitle>,
)

@OptIn(UnstableApi::class)
class PlayerActivity : AppCompatActivity() {

  companion object {
    const val EXTRA_PAYLOAD_JSON = "winstream_payload_json"
    const val RESULT_POSITION_SECS = "position_secs"
    const val RESULT_DURATION_SECS = "duration_secs"
    const val RESULT_COMPLETED = "completed"
    const val RESULT_NEXT_EPISODE_KEY = "next_episode_key"
    const val RESULT_ERROR = "error"

    private const val DEFAULT_USER_AGENT =
      "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"

    private val SPEED_OPTIONS = listOf(0.5f, 0.75f, 1.0f, 1.25f, 1.5f, 2.0f)
  }

  private lateinit var playerView: PlayerView
  private lateinit var topHud: LinearLayout
  private lateinit var txtTitle: TextView
  private lateinit var txtSubtitle: TextView
  private lateinit var txtStatusBanner: TextView
  private lateinit var loadingSpinner: ProgressBar
  private lateinit var errorCard: LinearLayout
  private lateinit var txtErrorMsg: TextView
  private lateinit var btnBack: Button
  private lateinit var btnSources: Button
  private lateinit var btnTracks: Button
  private lateinit var btnSpeed: Button
  private lateinit var btnNextEpisode: Button
  private lateinit var btnRetry: Button
  private lateinit var btnErrorSources: Button
  private lateinit var btnExternalPlayer: Button

  private var player: ExoPlayer? = null
  private var trackSelector: DefaultTrackSelector? = null

  private val handler = Handler(Looper.getMainLooper())
  private var hideStatusRunnable: Runnable? = null

  private var mediaTitle: String = "WinStream"
  private var episodeKey: String = ""
  private var episodeTitle: String = ""
  private var pluginName: String = ""
  private var resumeSecs: Double = 0.0
  private var scrobbleThreshold: Double = 85.0
  private var hasNextEpisode: Boolean = false
  private var nextEpisodeKey: String? = null
  private var nextEpisodeLabel: String = "Next Ep"
  private var preferredAudioLang: String = "en"
  private var preferredSubtitleLang: String = "en"
  private var audioPreference: String = "sub"

  private val sources = mutableListOf<NativeSource>()
  private var currentSourceIndex: Int = 0
  private val failedSourceIndices = mutableSetOf<Int>()
  private var currentSpeed: Float = 1.0f
  private var hasAppliedInitialSeek: Boolean = false
  private var didFinishWithResult: Boolean = false
  private var lastKnownPosSecs: Double = 0.0
  private var lastKnownDurSecs: Double = 0.0
  private var playbackEnded: Boolean = false

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    WindowCompat.setDecorFitsSystemWindows(window, false)
    setContentView(R.layout.activity_player)
    hideSystemBars()

    bindViews()
    if (!parsePayload(intent.getStringExtra(EXTRA_PAYLOAD_JSON))) {
      returnError("Invalid playback payload.")
      return
    }

    setupHeaderAndButtons()
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        finishWithProgress(null)
      }
    })

    loadSource(currentSourceIndex, resumeOverrideSecs = resumeSecs, clearFailures = false)
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) hideSystemBars()
  }

  override fun onStop() {
    snapshotProgress()
    player?.pause()
    super.onStop()
  }

  override fun onDestroy() {
    hideStatusRunnable?.let { handler.removeCallbacks(it) }
    releasePlayer()
    super.onDestroy()
  }

  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
    if (event.action == KeyEvent.ACTION_DOWN) {
      when (event.keyCode) {
        KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> {
          player?.let { if (it.isPlaying) it.pause() else it.play() }
          return true
        }
        KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> {
          player?.seekForward()
          return true
        }
        KeyEvent.KEYCODE_MEDIA_REWIND -> {
          player?.seekBack()
          return true
        }
      }
    }
    return super.dispatchKeyEvent(event)
  }

  private fun hideSystemBars() {
    val controller = WindowInsetsControllerCompat(window, window.decorView)
    controller.systemBarsBehavior =
      WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    controller.hide(WindowInsetsCompat.Type.systemBars())
  }

  private fun bindViews() {
    playerView = findViewById(R.id.player_view)
    topHud = findViewById(R.id.top_hud)
    txtTitle = findViewById(R.id.txt_title)
    txtSubtitle = findViewById(R.id.txt_subtitle)
    txtStatusBanner = findViewById(R.id.txt_status_banner)
    loadingSpinner = findViewById(R.id.loading_spinner)
    errorCard = findViewById(R.id.error_card)
    txtErrorMsg = findViewById(R.id.txt_error_msg)
    btnBack = findViewById(R.id.btn_back)
    btnSources = findViewById(R.id.btn_sources)
    btnTracks = findViewById(R.id.btn_tracks)
    btnSpeed = findViewById(R.id.btn_speed)
    btnNextEpisode = findViewById(R.id.btn_next_episode)
    btnRetry = findViewById(R.id.btn_retry)
    btnErrorSources = findViewById(R.id.btn_error_sources)
    btnExternalPlayer = findViewById(R.id.btn_external_player)
  }

  private fun parsePayload(rawJson: String?): Boolean {
    if (rawJson.isNullOrBlank()) return false
    return try {
      val root = JSONObject(rawJson)
      mediaTitle = root.optString("title", "WinStream")
      episodeKey = root.optString("episodeKey", "")
      episodeTitle = root.optString("episodeTitle", "")
      pluginName = root.optString("pluginName", "")
      resumeSecs = root.optDouble("resumeSecs", 0.0).coerceAtLeast(0.0)
      lastKnownPosSecs = resumeSecs
      scrobbleThreshold = root.optDouble("scrobbleThreshold", 85.0).coerceIn(50.0, 99.0)
      hasNextEpisode = root.optBoolean("hasNextEpisode", false)
      nextEpisodeKey = root.optString("nextEpisodeKey", "").takeIf { it.isNotBlank() }
      nextEpisodeLabel = root.optString("nextEpisodeLabel", "Next Ep").ifBlank { "Next Ep" }
      preferredAudioLang = root.optString("preferredAudioLang", "en").ifBlank { "en" }
      preferredSubtitleLang = root.optString("preferredSubtitleLang", "en").ifBlank { "en" }
      audioPreference = root.optString("audioPreference", "sub").ifBlank { "sub" }

      val arr = root.optJSONArray("sources") ?: JSONArray()
      sources.clear()
      for (i in 0 until arr.length()) {
        val obj = arr.optJSONObject(i) ?: continue
        val url = obj.optString("url", "").trim()
        if (url.isBlank()) continue
        val headersMap = mutableMapOf<String, String>()
        val hObj = obj.optJSONObject("headers")
        if (hObj != null) {
          val keys = hObj.keys()
          while (keys.hasNext()) {
            val k = keys.next()
            val v = hObj.optString(k, "")
            if (k.isNotBlank() && v.isNotBlank() && !k.any { it.isISOControl() } && !v.any { it.isISOControl() }) {
              headersMap[k] = v
            }
          }
        }
        val subsList = mutableListOf<NativeSubtitle>()
        val sArr = obj.optJSONArray("subtitles") ?: JSONArray()
        for (j in 0 until sArr.length()) {
          val sObj = sArr.optJSONObject(j) ?: continue
          val sUrl = sObj.optString("url", "").trim()
          if (sUrl.isBlank()) continue
          subsList.add(
            NativeSubtitle(
              url = sUrl,
              label = sObj.optString("label", "Subtitle ${j + 1}").ifBlank { "Subtitle ${j + 1}" },
              lang = sObj.optString("lang", "").trim(),
            )
          )
        }
        sources.add(
          NativeSource(
            url = url,
            label = obj.optString("label", "Source ${i + 1}").ifBlank { "Source ${i + 1}" },
            quality = obj.optString("quality", "").trim(),
            streamType = obj.optString("streamType", "auto").trim(),
            headers = headersMap,
            subtitles = subsList,
          )
        )
      }
      if (sources.isEmpty()) return false
      currentSourceIndex = root.optInt("selectedSourceIndex", 0).coerceIn(0, sources.lastIndex)
      true
    } catch (_: Exception) {
      false
    }
  }

  private fun setupHeaderAndButtons() {
    txtTitle.text = if (episodeKey.isNotBlank()) "$mediaTitle · $episodeKey" else mediaTitle
    updateSubtitleText()

    btnSources.visibility = if (sources.size > 1) View.VISIBLE else View.GONE
    btnErrorSources.visibility = if (sources.size > 1) View.VISIBLE else View.GONE
    if (hasNextEpisode && !nextEpisodeKey.isNullOrBlank()) {
      btnNextEpisode.visibility = View.VISIBLE
      btnNextEpisode.text = nextEpisodeLabel
    } else {
      btnNextEpisode.visibility = View.GONE
    }

    btnBack.setOnClickListener { finishWithProgress(null) }
    btnSources.setOnClickListener { showSourcePickerDialog() }
    btnErrorSources.setOnClickListener { showSourcePickerDialog() }
    btnTracks.setOnClickListener { showTracksDialog() }
    btnSpeed.setOnClickListener { showSpeedDialog() }
    btnNextEpisode.setOnClickListener { finishWithProgress(nextEpisodeKey) }
    btnRetry.setOnClickListener {
      failedSourceIndices.remove(currentSourceIndex)
      loadSource(currentSourceIndex, resumeOverrideSecs = lastKnownPosSecs, clearFailures = false)
    }
    btnExternalPlayer.setOnClickListener { openCurrentInExternalPlayer() }

    playerView.setControllerVisibilityListener(
      PlayerView.ControllerVisibilityListener { visibility ->
        topHud.visibility = visibility
      }
    )
  }

  private fun updateSubtitleText() {
    val src = sources.getOrNull(currentSourceIndex)
    val parts = mutableListOf<String>()
    if (episodeTitle.isNotBlank()) parts.add(episodeTitle)
    if (pluginName.isNotBlank()) parts.add(pluginName)
    if (src != null) {
      if (src.quality.isNotBlank()) parts.add(src.quality)
      if (sources.size > 1) parts.add("${currentSourceIndex + 1}/${sources.size}")
    }
    txtSubtitle.text = parts.joinToString(" · ")
  }

  private fun inferMimeType(src: NativeSource): String? {
    val lower = src.url.lowercase()
    return when {
      src.streamType.equals("hls", ignoreCase = true) || lower.contains(".m3u8") ->
        MimeTypes.APPLICATION_M3U8
      lower.contains(".mpd") -> MimeTypes.APPLICATION_MPD
      lower.contains(".mkv") -> MimeTypes.VIDEO_MATROSKA
      lower.contains(".webm") -> MimeTypes.VIDEO_WEBM
      lower.contains(".mp4") || lower.contains(".m4v") -> MimeTypes.VIDEO_MP4
      else -> null
    }
  }

  private fun loadSource(index: Int, resumeOverrideSecs: Double, clearFailures: Boolean) {
    if (sources.isEmpty()) return
    if (clearFailures) failedSourceIndices.clear()
    currentSourceIndex = index.coerceIn(0, sources.lastIndex)
    val src = sources[currentSourceIndex]

    updateSubtitleText()
    errorCard.visibility = View.GONE
    loadingSpinner.visibility = View.VISIBLE

    releasePlayer()

    val selector = DefaultTrackSelector(this).apply {
      val params = buildUponParameters()
        .setPreferredAudioLanguage(preferredAudioLang)
      if (audioPreference.equals("sub", ignoreCase = true)) {
        params.setPreferredTextLanguage(preferredSubtitleLang)
      }
      setParameters(params.build())
    }
    trackSelector = selector

    val ua = src.headers.entries
      .firstOrNull { it.key.equals("user-agent", ignoreCase = true) }
      ?.value
      ?: DEFAULT_USER_AGENT

    val dataSourceFactory = DefaultHttpDataSource.Factory()
      .setAllowCrossProtocolRedirects(true)
      .setConnectTimeoutMs(12_000)
      .setReadTimeoutMs(20_000)
      .setUserAgent(ua)
      .setDefaultRequestProperties(src.headers)

    val mediaSourceFactory = DefaultMediaSourceFactory(dataSourceFactory)

    val subtitleConfigs = src.subtitles.mapIndexed { idx, sub ->
      val lower = sub.url.lowercase()
      val mime = if (lower.contains(".srt")) MimeTypes.APPLICATION_SUBRIP else MimeTypes.TEXT_VTT
      val builder = MediaItem.SubtitleConfiguration.Builder(Uri.parse(sub.url))
        .setMimeType(mime)
        .setLabel(sub.label)
      if (sub.lang.isNotBlank()) {
        builder.setLanguage(sub.lang)
      }
      if (idx == 0 && audioPreference.equals("sub", ignoreCase = true)) {
        builder.setSelectionFlags(C.SELECTION_FLAG_DEFAULT)
      }
      builder.build()
    }

    val itemBuilder = MediaItem.Builder()
      .setUri(src.url)
      .setSubtitleConfigurations(subtitleConfigs)
    inferMimeType(src)?.let { itemBuilder.setMimeType(it) }

    val exo = ExoPlayer.Builder(this)
      .setMediaSourceFactory(mediaSourceFactory)
      .setTrackSelector(selector)
      .setSeekBackIncrementMs(10_000L)
      .setSeekForwardIncrementMs(10_000L)
      .build()

    player = exo
    playerView.player = exo
    exo.setPlaybackSpeed(currentSpeed)

    exo.addListener(object : Player.Listener {
      override fun onPlaybackStateChanged(state: Int) {
        when (state) {
          Player.STATE_BUFFERING -> {
            loadingSpinner.visibility = View.VISIBLE
          }
          Player.STATE_READY -> {
            loadingSpinner.visibility = View.GONE
            errorCard.visibility = View.GONE
            if (!hasAppliedInitialSeek && resumeOverrideSecs >= 10.0 && exo.duration > 0L) {
              val targetMs = (resumeOverrideSecs * 1000.0).toLong()
                .coerceAtMost((exo.duration - 2000L).coerceAtLeast(0L))
              if (targetMs > 0L) {
                exo.seekTo(targetMs)
              }
              hasAppliedInitialSeek = true
            }
            snapshotProgress()
          }
          Player.STATE_ENDED -> {
            loadingSpinner.visibility = View.GONE
            playbackEnded = true
            snapshotProgress()
            if (hasNextEpisode && !nextEpisodeKey.isNullOrBlank()) {
              finishWithProgress(nextEpisodeKey)
            } else {
              finishWithProgress(null)
            }
          }
          Player.STATE_IDLE -> Unit
        }
      }

      override fun onIsPlayingChanged(isPlaying: Boolean) {
        if (isPlaying) {
          loadingSpinner.visibility = View.GONE
          errorCard.visibility = View.GONE
        }
        snapshotProgress()
      }

      override fun onPlayerError(error: PlaybackException) {
        loadingSpinner.visibility = View.GONE
        failedSourceIndices.add(currentSourceIndex)
        val nextIndex = sources.indices.firstOrNull { !failedSourceIndices.contains(it) }
        if (nextIndex != null) {
          showStatusBanner("Source ${currentSourceIndex + 1} failed — trying ${nextIndex + 1}/${sources.size}...")
          loadSource(nextIndex, resumeOverrideSecs = lastKnownPosSecs, clearFailures = false)
          return
        }
        val codeName = error.errorCodeName
        val detail = error.cause?.message ?: error.message ?: "Unable to play stream"
        txtErrorMsg.text = "$codeName: $detail"
        errorCard.visibility = View.VISIBLE
        topHud.visibility = View.VISIBLE
      }
    })

    exo.setMediaItem(itemBuilder.build())
    exo.prepare()
    exo.playWhenReady = true
  }

  private fun showStatusBanner(message: String) {
    txtStatusBanner.text = message
    txtStatusBanner.visibility = View.VISIBLE
    hideStatusRunnable?.let { handler.removeCallbacks(it) }
    val runnable = Runnable { txtStatusBanner.visibility = View.GONE }
    hideStatusRunnable = runnable
    handler.postDelayed(runnable, 2800L)
  }

  private fun showSourcePickerDialog() {
    if (sources.isEmpty()) return
    val items = sources.mapIndexed { idx, s ->
      val mark = if (idx == currentSourceIndex) "● " else ""
      val qual = if (s.quality.isNotBlank()) " [${s.quality}]" else ""
      val shortLabel = if (s.label.length > 72) s.label.take(69) + "..." else s.label
      "$mark$shortLabel$qual"
    }.toTypedArray()

    AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
      .setTitle("Select Source")
      .setSingleChoiceItems(items, currentSourceIndex) { dialog, which ->
        dialog.dismiss()
        if (which != currentSourceIndex) {
          snapshotProgress()
          failedSourceIndices.remove(which)
          loadSource(which, resumeOverrideSecs = lastKnownPosSecs, clearFailures = false)
        }
      }
      .setNegativeButton("Cancel", null)
      .show()
  }

  private fun showSpeedDialog() {
    val labels = SPEED_OPTIONS.map { sp ->
      if (sp == 1.0f) "1x (Normal)" else "${sp}x"
    }.toTypedArray()
    val checked = SPEED_OPTIONS.indexOfFirst { it == currentSpeed }.coerceAtLeast(2)

    AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
      .setTitle("Playback Speed")
      .setSingleChoiceItems(labels, checked) { dialog, which ->
        currentSpeed = SPEED_OPTIONS[which]
        player?.setPlaybackSpeed(currentSpeed)
        btnSpeed.text = if (currentSpeed == 1.0f) "1x" else "${currentSpeed}x"
        dialog.dismiss()
      }
      .setNegativeButton("Cancel", null)
      .show()
  }

  private fun showTracksDialog() {
    val options = arrayOf("Audio Track", "Subtitles", "Video Quality")
    AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
      .setTitle("Tracks & Quality")
      .setItems(options) { _, which ->
        when (which) {
          0 -> showTrackTypeDialog(C.TRACK_TYPE_AUDIO, "Audio Track", allowDisable = false)
          1 -> showTrackTypeDialog(C.TRACK_TYPE_TEXT, "Subtitles", allowDisable = true)
          2 -> showTrackTypeDialog(C.TRACK_TYPE_VIDEO, "Video Quality", allowDisable = false)
        }
      }
      .setNegativeButton("Close", null)
      .show()
  }

  private data class TrackChoice(
    val label: String,
    val group: Tracks.Group?,
    val trackIndex: Int,
    val isDisable: Boolean,
    val isSelected: Boolean,
  )

  private fun showTrackTypeDialog(trackType: Int, title: String, allowDisable: Boolean) {
    val exo = player ?: return
    val selector = trackSelector ?: return
    val choices = mutableListOf<TrackChoice>()

    if (allowDisable) {
      val disabled = selector.parameters.disabledTrackTypes.contains(trackType)
      choices.add(TrackChoice("Off", null, -1, isDisable = true, isSelected = disabled))
    } else {
      val hasOverride = selector.parameters.overrides.values.any { it.type == trackType }
      choices.add(TrackChoice("Auto", null, -1, isDisable = false, isSelected = !hasOverride))
    }

    for (group in exo.currentTracks.groups) {
      if (group.type != trackType || !group.isSupported) continue
      for (i in 0 until group.length) {
        if (!group.isTrackSupported(i)) continue
        val fmt = group.getTrackFormat(i)
        val label = when (trackType) {
          C.TRACK_TYPE_VIDEO -> {
            val h = if (fmt.height > 0) "${fmt.height}p" else "Unknown"
            val br = if (fmt.bitrate > 0) " (${fmt.bitrate / 1000} kbps)" else ""
            "$h$br"
          }
          else -> {
            val name = fmt.label?.takeIf { it.isNotBlank() }
            val lang = fmt.language?.takeIf { it.isNotBlank() }
            listOfNotNull(name, lang).joinToString(" · ").ifBlank { "Track ${choices.size}" }
          }
        }
        choices.add(
          TrackChoice(
            label = label,
            group = group,
            trackIndex = i,
            isDisable = false,
            isSelected = group.isTrackSelected(i),
          )
        )
      }
    }

    if (choices.size <= 1) {
      Toast.makeText(this, "No alternate $title tracks available", Toast.LENGTH_SHORT).show()
      return
    }

    val labels = choices.map { it.label }.toTypedArray()
    val checked = choices.indexOfFirst { it.isSelected }.coerceAtLeast(0)

    AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
      .setTitle(title)
      .setSingleChoiceItems(labels, checked) { dialog, which ->
        val picked = choices[which]
        val builder = selector.buildUponParameters().clearOverridesOfType(trackType)
        when {
          picked.isDisable -> {
            builder.setTrackTypeDisabled(trackType, true)
          }
          picked.group == null -> {
            builder.setTrackTypeDisabled(trackType, false)
          }
          else -> {
            builder.setTrackTypeDisabled(trackType, false)
            builder.addOverride(TrackSelectionOverride(picked.group.mediaTrackGroup, picked.trackIndex))
          }
        }
        selector.setParameters(builder.build())
        dialog.dismiss()
      }
      .setNegativeButton("Cancel", null)
      .show()
  }

  private fun openCurrentInExternalPlayer() {
    val src = sources.getOrNull(currentSourceIndex) ?: return
    val mime = inferMimeType(src) ?: "video/*"
    try {
      val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(Uri.parse(src.url), mime)
        putExtra("title", if (episodeKey.isNotBlank()) "$mediaTitle $episodeKey" else mediaTitle)
      }
      startActivity(Intent.createChooser(intent, "Open stream in..."))
    } catch (_: Exception) {
      Toast.makeText(
        this,
        "Install VLC, mpv-android, or MX Player to open externally.",
        Toast.LENGTH_LONG
      ).show()
    }
  }

  private fun snapshotProgress() {
    val exo = player ?: return
    val posMs = exo.currentPosition
    val durMs = exo.duration
    if (posMs >= 0L) lastKnownPosSecs = posMs / 1000.0
    if (durMs != C.TIME_UNSET && durMs > 0L) lastKnownDurSecs = durMs / 1000.0
  }

  private fun releasePlayer() {
    playerView.player = null
    player?.release()
    player = null
    trackSelector = null
  }

  private fun returnError(message: String) {
    if (didFinishWithResult) return
    didFinishWithResult = true
    val data = Intent().apply {
      putExtra(RESULT_POSITION_SECS, 0.0)
      putExtra(RESULT_DURATION_SECS, 0.0)
      putExtra(RESULT_COMPLETED, false)
      putExtra(RESULT_ERROR, message)
    }
    setResult(Activity.RESULT_OK, data)
    finish()
  }

  private fun finishWithProgress(requestedNextEpisodeKey: String?) {
    if (didFinishWithResult) return
    didFinishWithResult = true
    snapshotProgress()
    val pct = if (lastKnownDurSecs > 0.0) (lastKnownPosSecs / lastKnownDurSecs) * 100.0 else 0.0
    val completed = playbackEnded || (lastKnownDurSecs > 0.0 && pct >= scrobbleThreshold)
    val data = Intent().apply {
      putExtra(RESULT_POSITION_SECS, lastKnownPosSecs)
      putExtra(RESULT_DURATION_SECS, lastKnownDurSecs)
      putExtra(RESULT_COMPLETED, completed)
      if (!requestedNextEpisodeKey.isNullOrBlank()) {
        putExtra(RESULT_NEXT_EPISODE_KEY, requestedNextEpisodeKey)
      }
    }
    setResult(Activity.RESULT_OK, data)
    finish()
  }
}
