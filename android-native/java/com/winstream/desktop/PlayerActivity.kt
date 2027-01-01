package com.winstream.desktop

import android.app.Activity
import android.app.PictureInPictureParams
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Rational
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import kotlin.math.abs
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.SeekBar
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.annotation.OptIn
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.CaptionStyleCompat
import androidx.media3.ui.PlayerView
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import java.util.Locale
import java.util.concurrent.TimeUnit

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

data class NativeEpisode(
  val episodeKey: String,
  val displayLabel: String = "",
  val title: String,
  val completed: Boolean,
  val positionSecs: Double,
  val durationSecs: Double,
)

data class NativeSkipInterval(
  val label: String,
  val startSecs: Double,
  val endSecs: Double,
)

@OptIn(UnstableApi::class)
class PlayerActivity : AppCompatActivity() {

  companion object {
    const val EXTRA_PAYLOAD_JSON = "winstream_payload_json"
    const val RESULT_POSITION_SECS = "position_secs"
    const val RESULT_DURATION_SECS = "duration_secs"
    const val RESULT_COMPLETED = "completed"
    const val RESULT_NEXT_EPISODE_KEY = "next_episode_key"
    const val RESULT_FINAL_EPISODE_KEY = "final_episode_key"
    const val RESULT_ERROR = "error"

    private const val DEFAULT_USER_AGENT =
      "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"

    private const val HUD_AUTO_HIDE_MS = 3200L
    private const val SEEK_INCREMENT_MS = 10_000L
    private val SPEED_OPTIONS = listOf(0.5f, 0.75f, 1.0f, 1.25f, 1.5f, 2.0f)
    private val RESIZE_MODES = listOf(
      AspectRatioFrameLayout.RESIZE_MODE_FIT to "Fit",
      AspectRatioFrameLayout.RESIZE_MODE_ZOOM to "Zoom",
      AspectRatioFrameLayout.RESIZE_MODE_FILL to "Fill",
    )
    private const val PLAYER_PREFS_NAME = "winstream_player_prefs"
    private const val SUBTITLE_PREFS_NAME = "winstream_subtitle_prefs"
    private val SUBTITLE_SIZES = listOf(
      "Extra Small" to 0.032f,
      "Small" to 0.042f,
      "Medium" to 0.0533f,
      "Large" to 0.070f,
      "Extra Large" to 0.088f,
      "Huge" to 0.108f,
    )
    private val SUBTITLE_BACKGROUNDS = listOf(
      "Transparent" to Color.TRANSPARENT,
      "Light Tint (25%)" to Color.argb(64, 0, 0, 0),
      "Semi-Dark (55%)" to Color.argb(140, 0, 0, 0),
      "Solid Black" to Color.BLACK,
    )
    private val SUBTITLE_COLORS = listOf(
      "White" to Color.WHITE,
      "Yellow" to Color.rgb(254, 240, 138),
      "Cyan" to Color.rgb(103, 232, 249),
      "Green" to Color.rgb(134, 239, 172),
      "Light Gray" to Color.rgb(212, 212, 216),
    )
    private val SUBTITLE_EDGES = listOf(
      "Outline" to CaptionStyleCompat.EDGE_TYPE_OUTLINE,
      "Drop Shadow" to CaptionStyleCompat.EDGE_TYPE_DROP_SHADOW,
      "Depressed" to CaptionStyleCompat.EDGE_TYPE_DEPRESSED,
      "Raised" to CaptionStyleCompat.EDGE_TYPE_RAISED,
      "None" to CaptionStyleCompat.EDGE_TYPE_NONE,
    )
    private val SUBTITLE_POSITIONS = listOf(
      "Low (4%)" to 0.04f,
      "Default (8%)" to 0.08f,
      "Raised (15%)" to 0.15f,
      "High (24%)" to 0.24f,
    )
    private val SUBTITLE_FONTS = listOf(
      "Sans Bold" to Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD),
      "Sans Regular" to Typeface.SANS_SERIF,
      "Serif" to Typeface.SERIF,
      "Monospace" to Typeface.MONOSPACE,
    )
  }

  private lateinit var playerView: PlayerView
  private lateinit var touchOverlay: View
  private lateinit var hudContainer: FrameLayout
  private lateinit var centerControls: LinearLayout
  private lateinit var txtTitle: TextView
  private lateinit var txtEpBadge: TextView
  private lateinit var txtSubtitle: TextView
  private lateinit var txtSourcePill: TextView
  private lateinit var txtSpeedPill: TextView
  private lateinit var txtTime: TextView
  private lateinit var txtNextEpisode: TextView
  private lateinit var txtOsd: TextView
  private lateinit var txtStatusBanner: TextView
  private lateinit var seekBar: SeekBar
  private lateinit var loadingSpinner: ProgressBar
  private lateinit var errorCard: LinearLayout
  private lateinit var txtErrorMsg: TextView

  private lateinit var btnBack: ImageButton
  private lateinit var btnSources: LinearLayout
  private lateinit var btnTracks: LinearLayout
  private lateinit var btnSpeed: LinearLayout
  private lateinit var btnSleep: TextView
  private lateinit var btnResize: ImageButton
  private lateinit var btnPip: TextView
  private lateinit var btnSkipInterval: Button
  private lateinit var upNextCard: LinearLayout
  private lateinit var txtUpNextCountdown: TextView
  private lateinit var txtUpNextTitle: TextView
  private lateinit var btnUpNextCancel: Button
  private lateinit var btnUpNextPlay: Button
  private lateinit var btnLock: ImageButton
  private lateinit var btnUnlock: LinearLayout
  private lateinit var btnCenterRew: ImageButton
  private lateinit var btnCenterPlayPause: ImageButton
  private lateinit var btnCenterFwd: ImageButton
  private lateinit var btnBottomPlayPause: ImageButton
  private lateinit var btnBottomRew: ImageButton
  private lateinit var btnBottomFwd: ImageButton
  private lateinit var btnEpisodes: LinearLayout
  private lateinit var btnNextEpisode: LinearLayout
  private lateinit var btnBottomExternal: ImageButton
  private lateinit var btnRetry: Button
  private lateinit var btnErrorSources: Button
  private lateinit var btnExternalPlayer: Button

  private var player: ExoPlayer? = null
  private var trackSelector: DefaultTrackSelector? = null
  private lateinit var gestureDetector: GestureDetector

  private val handler = Handler(Looper.getMainLooper())
  private var hideHudRunnable: Runnable? = null
  private var hideOsdRunnable: Runnable? = null
  private var hideStatusRunnable: Runnable? = null

  private val progressTickRunnable = object : Runnable {
    override fun run() {
      updateProgressUi()
      handler.postDelayed(this, 500L)
    }
  }

  private var mediaTitle: String = "WinStream"
  private var episodeKey: String = ""
  private var episodeBadge: String = ""
  private var episodeTitle: String = ""
  private var pluginName: String = ""
  private var resumeSecs: Double = 0.0
  private var scrobbleThreshold: Double = 85.0
  private var hasNextEpisode: Boolean = false
  private var nextEpisodeKey: String? = null
  private var nextEpisodeLabel: String = "Next"
  private var preferredAudioLang: String = "en"
  private var preferredSubtitleLang: String = "en"
  private var audioPreference: String = "sub"
  private var manualSkipSecs: Int = 85
  private var imdbId: String = ""
  private var mediaCategory: String = "movies"
  private var seasonNumber: Int = 0
  private var episodeNumber: Int = 0

  private val sources = mutableListOf<NativeSource>()
  private val onlineSubtitles = mutableListOf<NativeSubtitle>()
  private val localSubtitleFiles = mutableMapOf<String, File>()
  private var subtitleOffsetMs: Long = 0L
  private var selectedOnlineSubUrl: String? = null
  private var autoOnlineSubChecked: Boolean = false
  private var manualSkipUsed: Boolean = false
  private var isManualSkipShowing: Boolean = false
  private var isLongPressSpeedActive: Boolean = false
  private var sleepTimerRemainingSecs: Int = 0
  private var sleepTimerEndOfEpisode: Boolean = false
  private var sleepTimerRunnable: Runnable? = null
  private var upNextCountdownSecs: Int = -1
  private var upNextRunnable: Runnable? = null
  private var transientRetryRunnable: Runnable? = null
  private val transientRetriesPerSource = mutableMapOf<Int, Int>()
  private val prewarmedKeysRequested = mutableSetOf<String>()
  private var isSwitchingEpisodeInPlace: Boolean = false
  private var initialEpisodeKeyFromIntent: String = ""
  private var switchedEpisodeInPlace: Boolean = false

  private val sidecarHttp by lazy {
    OkHttpClient.Builder()
      .connectTimeout(7, TimeUnit.SECONDS)
      .readTimeout(10, TimeUnit.SECONDS)
      .followRedirects(true)
      .followSslRedirects(true)
      .build()
  }

  private val episodes = mutableListOf<NativeEpisode>()
  private val skipIntervals = mutableListOf<NativeSkipInterval>()
  private val autoSkippedIndices = mutableSetOf<Int>()
  private var activeSkipInterval: NativeSkipInterval? = null
  private var autoSkipIntro: Boolean = false
  private var subtitleSizeIdx: Int = 2
  private var subtitleBgIdx: Int = 0
  private var subtitleColorIdx: Int = 0
  private var subtitleEdgeIdx: Int = 0
  private var subtitlePosIdx: Int = 1
  private var subtitleFontIdx: Int = 0
  private var subtitleOverrideEmbedded: Boolean = true
  private var isInPipMode: Boolean = false
  private lateinit var audioManager: AudioManager
  private var currentSourceIndex: Int = 0
  private val failedSourceIndices = mutableSetOf<Int>()
  private var currentSpeed: Float = 1.0f
  private var currentResizeIdx: Int = 0
  private var isHudVisible: Boolean = true
  private var isScreenLocked: Boolean = false
  private var isScrubbing: Boolean = false
  private var isDialogOpen: Boolean = false
  private var hasAppliedInitialSeek: Boolean = false
  private var hasWarnedUnsupportedAudio: Boolean = false
  private var preferFfmpegAudio: Boolean = false
  private var didFinishWithResult: Boolean = false
  private var lastKnownPosSecs: Double = 0.0
  private var lastKnownDurSecs: Double = 0.0
  private var playbackEnded: Boolean = false

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    WindowCompat.setDecorFitsSystemWindows(window, false)
    audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
    setContentView(R.layout.activity_player)
    hideSystemBars()

    bindViews()
    preferFfmpegAudio = getSharedPreferences(PLAYER_PREFS_NAME, Context.MODE_PRIVATE)
      .getBoolean("prefer_ffmpeg_audio", false)
    loadSubtitlePrefs()
    applySubtitleAppearance()
    if (!parsePayload(intent.getStringExtra(EXTRA_PAYLOAD_JSON))) {
      returnError("Invalid playback payload.")
      return
    }

    setupHeaderAndButtons()
    setupGestures()
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        if (isScreenLocked) {
          showOsd("Screen locked")
          return
        }
        if (upNextCard.visibility == View.VISIBLE) {
          cancelUpNextCountdown()
          return
        }
        finishWithProgress(null)
      }
    })

    initialEpisodeKeyFromIntent = episodeKey
    handler.post(progressTickRunnable)
    loadSource(currentSourceIndex, resumeOverrideSecs = resumeSecs, clearFailures = false)
    maybeFetchOnlineSkipIntervals()
    maybeAutoAttachOnlineSubtitles()
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus && !isInPipMode) hideSystemBars()
  }

  override fun onUserLeaveHint() {
    super.onUserLeaveHint()
    if (player?.isPlaying == true && !isScreenLocked) {
      enterPipMode()
    }
  }

  override fun onPictureInPictureModeChanged(
    isInPictureInPictureMode: Boolean,
    newConfig: Configuration,
  ) {
    super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
    isInPipMode = isInPictureInPictureMode
    if (isInPictureInPictureMode) {
      cancelHudAutoHide()
      hudContainer.visibility = View.GONE
      btnUnlock.visibility = View.GONE
      btnSkipInterval.visibility = View.GONE
      upNextCard.visibility = View.GONE
      txtOsd.visibility = View.GONE
      txtStatusBanner.visibility = View.GONE
    } else {
      hideSystemBars()
      if (!isScreenLocked) {
        setHudVisible(true, animate = false)
      }
    }
  }

  override fun onStop() {
    snapshotProgress()
    if (!isInPipMode) {
      player?.pause()
    }
    super.onStop()
  }

  override fun onDestroy() {
    handler.removeCallbacks(progressTickRunnable)
    hideHudRunnable?.let { handler.removeCallbacks(it) }
    hideOsdRunnable?.let { handler.removeCallbacks(it) }
    hideStatusRunnable?.let { handler.removeCallbacks(it) }
    sleepTimerRunnable?.let { handler.removeCallbacks(it) }
    upNextRunnable?.let { handler.removeCallbacks(it) }
    transientRetryRunnable?.let { handler.removeCallbacks(it) }
    releasePlayer()
    runCatching { sidecarHttp.dispatcher.executorService.shutdown() }
    super.onDestroy()
  }

  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
    if (event.action == KeyEvent.ACTION_DOWN) {
      when (event.keyCode) {
        KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_ESCAPE -> {
          if (upNextCard.visibility == View.VISIBLE) {
            cancelUpNextCountdown()
            return true
          }
          if (isHudVisible && !isScreenLocked && !isDialogOpen && errorCard.visibility != View.VISIBLE) {
            setHudVisible(false)
            return true
          }
        }
        KeyEvent.KEYCODE_MENU -> {
          if (!isScreenLocked) {
            showTracksDialog()
            return true
          }
        }
        KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> {
          togglePlayPause()
          return true
        }
        KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> {
          seekRelativeMs(SEEK_INCREMENT_MS)
          return true
        }
        KeyEvent.KEYCODE_MEDIA_REWIND -> {
          seekRelativeMs(-SEEK_INCREMENT_MS)
          return true
        }
        KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN -> {
          if (!isHudVisible && !isScreenLocked) {
            setHudVisible(true)
            btnCenterPlayPause.requestFocus()
            return true
          }
        }
        KeyEvent.KEYCODE_DPAD_LEFT -> {
          if (!isHudVisible && !isScreenLocked) {
            seekRelativeMs(-SEEK_INCREMENT_MS)
            return true
          }
        }
        KeyEvent.KEYCODE_DPAD_RIGHT -> {
          if (!isHudVisible && !isScreenLocked) {
            seekRelativeMs(SEEK_INCREMENT_MS)
            return true
          }
        }
        KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER -> {
          if (!isHudVisible && !isScreenLocked) {
            setHudVisible(true)
            btnCenterPlayPause.requestFocus()
            return true
          }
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
    touchOverlay = findViewById(R.id.touch_overlay)
    hudContainer = findViewById(R.id.hud_container)
    centerControls = findViewById(R.id.center_controls)
    txtTitle = findViewById(R.id.txt_title)
    txtEpBadge = findViewById(R.id.txt_ep_badge)
    txtSubtitle = findViewById(R.id.txt_subtitle)
    txtSourcePill = findViewById(R.id.txt_source_pill)
    txtSpeedPill = findViewById(R.id.txt_speed_pill)
    txtTime = findViewById(R.id.txt_time)
    txtNextEpisode = findViewById(R.id.txt_next_episode)
    txtOsd = findViewById(R.id.txt_osd)
    txtStatusBanner = findViewById(R.id.txt_status_banner)
    seekBar = findViewById(R.id.seek_bar)
    loadingSpinner = findViewById(R.id.loading_spinner)
    errorCard = findViewById(R.id.error_card)
    txtErrorMsg = findViewById(R.id.txt_error_msg)

    btnBack = findViewById(R.id.btn_back)
    btnSources = findViewById(R.id.btn_sources)
    btnTracks = findViewById(R.id.btn_tracks)
    btnSpeed = findViewById(R.id.btn_speed)
    btnSleep = findViewById(R.id.btn_sleep)
    btnResize = findViewById(R.id.btn_resize)
    btnPip = findViewById(R.id.btn_pip)
    btnSkipInterval = findViewById(R.id.btn_skip_interval)
    upNextCard = findViewById(R.id.up_next_card)
    txtUpNextCountdown = findViewById(R.id.txt_up_next_countdown)
    txtUpNextTitle = findViewById(R.id.txt_up_next_title)
    btnUpNextCancel = findViewById(R.id.btn_up_next_cancel)
    btnUpNextPlay = findViewById(R.id.btn_up_next_play)
    btnLock = findViewById(R.id.btn_lock)
    btnUnlock = findViewById(R.id.btn_unlock)
    btnCenterRew = findViewById(R.id.btn_center_rew)
    btnCenterPlayPause = findViewById(R.id.btn_center_play_pause)
    btnCenterFwd = findViewById(R.id.btn_center_fwd)
    btnBottomPlayPause = findViewById(R.id.btn_bottom_play_pause)
    btnBottomRew = findViewById(R.id.btn_bottom_rew)
    btnBottomFwd = findViewById(R.id.btn_bottom_fwd)
    btnEpisodes = findViewById(R.id.btn_episodes)
    btnNextEpisode = findViewById(R.id.btn_next_episode)
    btnBottomExternal = findViewById(R.id.btn_bottom_external)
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
      episodeBadge = root.optString("episodeBadge", "").trim().ifBlank { episodeKey }
      episodeTitle = root.optString("episodeTitle", "")
      pluginName = root.optString("pluginName", "")
      resumeSecs = root.optDouble("resumeSecs", 0.0).coerceAtLeast(0.0)
      lastKnownPosSecs = resumeSecs
      scrobbleThreshold = root.optDouble("scrobbleThreshold", 85.0).coerceIn(50.0, 99.0)
      hasNextEpisode = root.optBoolean("hasNextEpisode", false)
      nextEpisodeKey = root.optString("nextEpisodeKey", "").takeIf { it.isNotBlank() }
      nextEpisodeLabel = root.optString("nextEpisodeLabel", "Next").ifBlank { "Next" }
      preferredAudioLang = root.optString("preferredAudioLang", "en").ifBlank { "en" }
      preferredSubtitleLang = root.optString("preferredSubtitleLang", "en").ifBlank { "en" }
      audioPreference = root.optString("audioPreference", "sub").ifBlank { "sub" }
      autoSkipIntro = root.optBoolean("autoSkipIntro", false)
      manualSkipSecs = root.optInt("manualSkipSecs", 85).coerceIn(15, 300)
      imdbId = root.optString("imdbId", "").trim().substringBefore(":")
      mediaCategory = root.optString("category", "movies").trim().lowercase(Locale.US).ifBlank { "movies" }
      seasonNumber = root.optInt("seasonNumber", 0).coerceAtLeast(0)
      episodeNumber = root.optInt("episodeNumber", 0).coerceAtLeast(0)

      onlineSubtitles.clear()
      selectedOnlineSubUrl = null
      autoOnlineSubChecked = false
      subtitleOffsetMs = 0L
      manualSkipUsed = false
      isManualSkipShowing = false
      playbackEnded = false
      lastKnownDurSecs = 0.0
      transientRetriesPerSource.clear()

      val skipArr = root.optJSONArray("skipIntervals") ?: JSONArray()
      skipIntervals.clear()
      autoSkippedIndices.clear()
      for (i in 0 until skipArr.length()) {
        val sk = skipArr.optJSONObject(i) ?: continue
        val start = sk.optDouble("startSecs", -1.0)
        val end = sk.optDouble("endSecs", -1.0)
        val label = sk.optString("label", "Skip Intro").ifBlank { "Skip Intro" }
        if (start >= 0.0 && end > start + 2.0) {
          skipIntervals.add(NativeSkipInterval(label = label, startSecs = start, endSecs = end))
        }
      }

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

      val epArr = root.optJSONArray("episodes") ?: JSONArray()
      episodes.clear()
      for (i in 0 until epArr.length()) {
        val eObj = epArr.optJSONObject(i) ?: continue
        val key = eObj.optString("episodeKey", "").trim()
        if (key.isBlank()) continue
        episodes.add(
          NativeEpisode(
            episodeKey = key,
            displayLabel = eObj.optString("displayLabel", "").trim().ifBlank { key },
            title = eObj.optString("title", key).ifBlank { key },
            completed = eObj.optBoolean("completed", false),
            positionSecs = eObj.optDouble("positionSecs", 0.0).coerceAtLeast(0.0),
            durationSecs = eObj.optDouble("durationSecs", 0.0).coerceAtLeast(0.0),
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
    txtTitle.text = mediaTitle
    if (episodeBadge.isNotBlank()) {
      txtEpBadge.text = episodeBadge
      txtEpBadge.visibility = View.VISIBLE
    } else {
      txtEpBadge.visibility = View.GONE
    }
    updateSubtitleText()

    btnSources.visibility = if (sources.size > 1) View.VISIBLE else View.GONE
    btnErrorSources.visibility = if (sources.size > 1) View.VISIBLE else View.GONE
    btnEpisodes.visibility = if (episodes.size > 1) View.VISIBLE else View.GONE

    if (hasNextEpisode && !nextEpisodeKey.isNullOrBlank()) {
      btnNextEpisode.visibility = View.VISIBLE
      txtNextEpisode.text = nextEpisodeLabel
    } else {
      btnNextEpisode.visibility = View.GONE
    }

    btnBack.setOnClickListener { finishWithProgress(null) }
    btnSources.setOnClickListener { showSourcePickerDialog() }
    btnErrorSources.setOnClickListener { showSourcePickerDialog() }
    btnTracks.setOnClickListener { showTracksDialog() }
    btnSpeed.setOnClickListener { showSpeedDialog() }
    btnSleep.setOnClickListener { showSleepTimerDialog() }
    btnResize.setOnClickListener { cycleResizeMode() }
    val pipSupported = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
      packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)
    btnPip.visibility = if (pipSupported) View.VISIBLE else View.GONE
    btnPip.setOnClickListener { enterPipMode() }
    btnSkipInterval.setOnClickListener {
      val exo = player ?: return@setOnClickListener
      val interval = activeSkipInterval
      if (interval != null) {
        val targetMs = (interval.endSecs * 1000.0).toLong().coerceAtLeast(0L)
        exo.seekTo(targetMs)
        lastKnownPosSecs = interval.endSecs
        btnSkipInterval.visibility = View.GONE
        showOsd(interval.label.replace("Skip ", "Skipped "))
      } else if (isManualSkipShowing) {
        manualSkipUsed = true
        isManualSkipShowing = false
        btnSkipInterval.visibility = View.GONE
        val durMs = exo.duration
        val rawTarget = exo.currentPosition + (manualSkipSecs.toLong() * 1000L)
        val clamped = if (durMs != C.TIME_UNSET && durMs > 0L) {
          rawTarget.coerceIn(0L, (durMs - 5000L).coerceAtLeast(0L))
        } else {
          rawTarget.coerceAtLeast(0L)
        }
        exo.seekTo(clamped)
        lastKnownPosSecs = clamped / 1000.0
        showOsd("Skipped +${manualSkipSecs}s")
      }
    }
    btnUpNextCancel.setOnClickListener { cancelUpNextCountdown() }
    btnUpNextPlay.setOnClickListener {
      val target = nextEpisodeKey
      cancelUpNextCountdown()
      if (!target.isNullOrBlank()) {
        triggerEpisodeSwitch(target)
      }
    }
    btnLock.setOnClickListener { setScreenLocked(true) }
    btnUnlock.setOnClickListener { setScreenLocked(false) }
    btnEpisodes.setOnClickListener { showEpisodesDialog() }
    btnNextEpisode.setOnClickListener {
      val target = nextEpisodeKey
      if (!target.isNullOrBlank()) {
        triggerEpisodeSwitch(target)
      }
    }
    btnBottomExternal.setOnClickListener { openCurrentInExternalPlayer() }
    btnExternalPlayer.setOnClickListener { openCurrentInExternalPlayer() }

    val toggleAction = View.OnClickListener { togglePlayPause() }
    val rewAction = View.OnClickListener { seekRelativeMs(-SEEK_INCREMENT_MS) }
    val fwdAction = View.OnClickListener { seekRelativeMs(SEEK_INCREMENT_MS) }

    btnCenterPlayPause.setOnClickListener(toggleAction)
    btnBottomPlayPause.setOnClickListener(toggleAction)
    btnCenterRew.setOnClickListener(rewAction)
    btnBottomRew.setOnClickListener(rewAction)
    btnCenterFwd.setOnClickListener(fwdAction)
    btnBottomFwd.setOnClickListener(fwdAction)

    btnRetry.setOnClickListener {
      failedSourceIndices.remove(currentSourceIndex)
      loadSource(currentSourceIndex, resumeOverrideSecs = lastKnownPosSecs, clearFailures = false, minResumeSecs = 2.0)
    }

    seekBar.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
      override fun onProgressChanged(bar: SeekBar?, progress: Int, fromUser: Boolean) {
        if (!fromUser) return
        val durMs = player?.duration ?: C.TIME_UNSET
        if (durMs != C.TIME_UNSET && durMs > 0L) {
          val targetMs = (durMs * progress.toLong()) / 1000L
          txtTime.text = "${formatDuration(targetMs)} / ${formatDuration(durMs)}"
        }
      }

      override fun onStartTrackingTouch(bar: SeekBar?) {
        isScrubbing = true
        cancelHudAutoHide()
      }

      override fun onStopTrackingTouch(bar: SeekBar?) {
        isScrubbing = false
        val exo = player
        val durMs = exo?.duration ?: C.TIME_UNSET
        if (exo != null && bar != null && durMs != C.TIME_UNSET && durMs > 0L) {
          val targetMs = (durMs * bar.progress.toLong()) / 1000L
          exo.seekTo(targetMs)
          lastKnownPosSecs = targetMs / 1000.0
        }
        scheduleHudAutoHide()
      }
    })
  }

  private fun setupGestures() {
    gestureDetector = GestureDetector(this, object : GestureDetector.SimpleOnGestureListener() {
      override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
        if (isScreenLocked) {
          val nowVisible = btnUnlock.visibility == View.VISIBLE
          btnUnlock.visibility = if (nowVisible) View.GONE else View.VISIBLE
          return true
        }
        setHudVisible(!isHudVisible)
        return true
      }

      override fun onDoubleTap(e: MotionEvent): Boolean {
        if (isScreenLocked) {
          showOsd("Screen locked")
          return true
        }
        val width = touchOverlay.width.coerceAtLeast(1)
        if (e.x < width * 0.45f) {
          seekRelativeMs(-SEEK_INCREMENT_MS)
        } else if (e.x > width * 0.55f) {
          seekRelativeMs(SEEK_INCREMENT_MS)
        } else {
          togglePlayPause()
        }
        return true
      }

      override fun onLongPress(e: MotionEvent) {
        if (isScreenLocked || isInPipMode) return
        val exo = player ?: return
        if (exo.isPlaying && !isLongPressSpeedActive) {
          isLongPressSpeedActive = true
          exo.setPlaybackSpeed(2.0f)
          txtOsd.text = "2× Speed (Hold)"
          txtOsd.visibility = View.VISIBLE
          txtOsd.alpha = 1f
          hideOsdRunnable?.let { handler.removeCallbacks(it) }
        }
      }
    })

    val touchSlop = ViewConfiguration.get(this).scaledTouchSlop
    var downX = 0f
    var downY = 0f
    var startBrightness = 0.5f
    var startVolume = 0
    var maxVolume = audioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
    var swipeMode = 0 // 0=none, 1=brightness, 2=volume

    touchOverlay.setOnTouchListener { _, event ->
      when (event.actionMasked) {
        MotionEvent.ACTION_DOWN -> {
          downX = event.x
          downY = event.y
          swipeMode = 0
          val attrBright = window.attributes.screenBrightness
          startBrightness = if (attrBright in 0.01f..1.0f) attrBright else 0.5f
          maxVolume = audioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
          startVolume = audioManager.getStreamVolume(AudioManager.STREAM_MUSIC)
        }
        MotionEvent.ACTION_MOVE -> {
          if (!isScreenLocked && !isInPipMode) {
            val dx = event.x - downX
            val dy = event.y - downY
            if (swipeMode == 0 && abs(dy) > touchSlop && abs(dy) > abs(dx) * 1.4f) {
              swipeMode = if (downX < touchOverlay.width * 0.5f) 1 else 2
            }
            val heightPx = touchOverlay.height.coerceAtLeast(1).toFloat()
            val deltaFraction = (-dy) / (heightPx * 0.65f)
            if (swipeMode == 1) {
              val next = (startBrightness + deltaFraction).coerceIn(0.05f, 1.0f)
              val lp = window.attributes
              lp.screenBrightness = next
              window.attributes = lp
              showOsd("Brightness: ${(next * 100f).toInt()}%")
              return@setOnTouchListener true
            } else if (swipeMode == 2) {
              val nextVol = (startVolume + deltaFraction * maxVolume).toInt().coerceIn(0, maxVolume)
              audioManager.setStreamVolume(AudioManager.STREAM_MUSIC, nextVol, 0)
              val pct = ((nextVol.toFloat() / maxVolume.toFloat()) * 100f).toInt()
              showOsd("Volume: $pct%")
              return@setOnTouchListener true
            }
          }
        }
        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
          if (isLongPressSpeedActive) {
            isLongPressSpeedActive = false
            player?.setPlaybackSpeed(currentSpeed)
            val label = if (currentSpeed == 1.0f) "1x" else "${currentSpeed}x"
            showOsd("Speed: $label")
            return@setOnTouchListener true
          }
          if (swipeMode != 0) {
            swipeMode = 0
            return@setOnTouchListener true
          }
        }
      }
      gestureDetector.onTouchEvent(event)
      true
    }
  }

  private fun enterPipMode() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
    if (!packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) return
    try {
      val params = PictureInPictureParams.Builder()
        .setAspectRatio(Rational(16, 9))
        .build()
      enterPictureInPictureMode(params)
    } catch (_: Exception) {
      showOsd("PiP unavailable")
    }
  }

  private fun setScreenLocked(locked: Boolean) {
    isScreenLocked = locked
    if (locked) {
      setHudVisible(false, animate = true)
      btnUnlock.visibility = View.VISIBLE
      showOsd("Controls Locked")
    } else {
      btnUnlock.visibility = View.GONE
      setHudVisible(true, animate = true)
      showOsd("Unlocked")
    }
  }

  private fun setHudVisible(visible: Boolean, animate: Boolean = true) {
    isHudVisible = visible
    cancelHudAutoHide()
    if (visible && !isScreenLocked) {
      hudContainer.visibility = View.VISIBLE
      if (animate) {
        hudContainer.animate().alpha(1f).setDuration(160L).start()
      } else {
        hudContainer.alpha = 1f
      }
      scheduleHudAutoHide()
    } else {
      if (animate) {
        hudContainer.animate().alpha(0f).setDuration(180L).withEndAction {
          if (!isHudVisible || isScreenLocked) {
            hudContainer.visibility = View.GONE
          }
        }.start()
      } else {
        hudContainer.alpha = 0f
        hudContainer.visibility = View.GONE
      }
    }
  }

  private fun cancelHudAutoHide() {
    hideHudRunnable?.let { handler.removeCallbacks(it) }
    hideHudRunnable = null
  }

  private fun scheduleHudAutoHide() {
    cancelHudAutoHide()
    if (isScrubbing || isDialogOpen || errorCard.visibility == View.VISIBLE) return
    val isPlaying = player?.isPlaying == true
    if (!isPlaying) return
    val runnable = Runnable {
      if (!isScrubbing && !isDialogOpen && errorCard.visibility != View.VISIBLE && player?.isPlaying == true) {
        setHudVisible(false, animate = true)
      }
    }
    hideHudRunnable = runnable
    handler.postDelayed(runnable, HUD_AUTO_HIDE_MS)
  }

  private fun togglePlayPause() {
    val exo = player ?: return
    if (exo.isPlaying) {
      exo.pause()
      showOsd("Paused")
      setHudVisible(true)
    } else {
      exo.play()
      showOsd("Playing")
      scheduleHudAutoHide()
    }
    updatePlayPauseIcons(exo.isPlaying)
  }

  private fun seekRelativeMs(deltaMs: Long) {
    val exo = player ?: return
    val durMs = exo.duration
    val rawTarget = exo.currentPosition + deltaMs
    val clamped = if (durMs != C.TIME_UNSET && durMs > 0L) {
      rawTarget.coerceIn(0L, durMs)
    } else {
      rawTarget.coerceAtLeast(0L)
    }
    exo.seekTo(clamped)
    lastKnownPosSecs = clamped / 1000.0
    updateProgressUi()
    showOsd(if (deltaMs < 0) "-10s" else "+10s")
    if (isHudVisible) scheduleHudAutoHide()
  }

  private fun cycleResizeMode() {
    currentResizeIdx = (currentResizeIdx + 1) % RESIZE_MODES.size
    val (mode, label) = RESIZE_MODES[currentResizeIdx]
    playerView.resizeMode = mode
    showOsd("Aspect: $label")
    scheduleHudAutoHide()
  }

  private fun updatePlayPauseIcons(isPlaying: Boolean) {
    val iconRes = if (isPlaying) R.drawable.ic_pause else R.drawable.ic_play
    btnCenterPlayPause.setImageResource(iconRes)
    btnBottomPlayPause.setImageResource(iconRes)
  }

  private fun updateProgressUi() {
    val exo = player ?: return
    if (isScrubbing) return
    val posMs = exo.currentPosition.coerceAtLeast(0L)
    val durMs = exo.duration
    if (durMs != C.TIME_UNSET && durMs > 0L) {
      seekBar.progress = ((posMs * 1000L) / durMs).toInt().coerceIn(0, 1000)
      val bufMs = exo.bufferedPosition.coerceAtLeast(0L)
      seekBar.secondaryProgress = ((bufMs * 1000L) / durMs).toInt().coerceIn(0, 1000)
      txtTime.text = "${formatDuration(posMs)} / ${formatDuration(durMs)}"

      // Pre-warm next episode payload at 85% progress so episode transitions are instant
      val pct = (posMs.toDouble() / durMs.toDouble()) * 100.0
      val nextKey = nextEpisodeKey
      if (pct >= 85.0 && hasNextEpisode && !nextKey.isNullOrBlank() && prewarmedKeysRequested.add(nextKey)) {
        MainActivity.prewarmEpisodePayload(nextKey)
      }
    } else {
      txtTime.text = formatDuration(posMs)
    }

    if (isInPipMode || isScreenLocked || upNextCard.visibility == View.VISIBLE) {
      btnSkipInterval.visibility = View.GONE
      activeSkipInterval = null
      isManualSkipShowing = false
      return
    }
    val posSecs = posMs / 1000.0
    val matchIdx = skipIntervals.indexOfFirst { posSecs >= it.startSecs && posSecs < it.endSecs - 1.5 }
    if (matchIdx >= 0) {
      isManualSkipShowing = false
      val interval = skipIntervals[matchIdx]
      if (autoSkipIntro && interval.label.contains("Intro", ignoreCase = true) && !autoSkippedIndices.contains(matchIdx)) {
        autoSkippedIndices.add(matchIdx)
        exo.seekTo((interval.endSecs * 1000.0).toLong().coerceAtLeast(0L))
        lastKnownPosSecs = interval.endSecs
        btnSkipInterval.visibility = View.GONE
        activeSkipInterval = null
        showOsd(interval.label.replace("Skip ", "Skipped "))
      } else {
        activeSkipInterval = interval
        btnSkipInterval.text = interval.label
        btnSkipInterval.visibility = View.VISIBLE
      }
    } else {
      activeSkipInterval = null
      val isEpisodic = episodeKey.isNotBlank() || mediaCategory == "series" || mediaCategory == "anime"
      val durSecs = if (durMs != C.TIME_UNSET && durMs > 0L) durMs / 1000.0 else 0.0
      val canManualSkip = isEpisodic &&
        !manualSkipUsed &&
        isHudVisible &&
        posSecs >= 3.0 &&
        posSecs <= 360.0 &&
        (durSecs <= 0.0 || posSecs + manualSkipSecs + 15.0 < durSecs)
      if (canManualSkip) {
        isManualSkipShowing = true
        btnSkipInterval.text = "Skip +${manualSkipSecs}s"
        btnSkipInterval.visibility = View.VISIBLE
      } else {
        isManualSkipShowing = false
        btnSkipInterval.visibility = View.GONE
      }
    }
  }

  private fun formatDuration(ms: Long): String {
    val totalSecs = (ms / 1000L).coerceAtLeast(0L)
    val hrs = totalSecs / 3600L
    val mins = (totalSecs % 3600L) / 60L
    val secs = totalSecs % 60L
    return if (hrs > 0L) {
      String.format(Locale.US, "%d:%02d:%02d", hrs, mins, secs)
    } else {
      String.format(Locale.US, "%02d:%02d", mins, secs)
    }
  }

  private fun updateSubtitleText() {
    val src = sources.getOrNull(currentSourceIndex)
    val parts = mutableListOf<String>()
    if (episodeTitle.isNotBlank() && !episodeTitle.equals(episodeBadge, ignoreCase = true)) {
      parts.add(episodeTitle)
    }
    if (pluginName.isNotBlank()) parts.add(pluginName)
    if (src != null) {
      if (src.quality.isNotBlank()) {
        txtSourcePill.text = src.quality
      } else {
        txtSourcePill.text = if (sources.size > 1) "${currentSourceIndex + 1}/${sources.size}" else "Source"
      }
      if (sources.size > 1) parts.add("Source ${currentSourceIndex + 1}/${sources.size}")
    }
    txtSubtitle.text = parts.joinToString(" · ")
  }

  private fun showOsd(message: String) {
    txtOsd.text = message
    txtOsd.visibility = View.VISIBLE
    txtOsd.alpha = 1f
    hideOsdRunnable?.let { handler.removeCallbacks(it) }
    val runnable = Runnable {
      txtOsd.animate().alpha(0f).setDuration(180L).withEndAction {
        txtOsd.visibility = View.GONE
      }.start()
    }
    hideOsdRunnable = runnable
    handler.postDelayed(runnable, 850L)
  }

  private fun showStatusBanner(message: String) {
    txtStatusBanner.text = message
    txtStatusBanner.visibility = View.VISIBLE
    hideStatusRunnable?.let { handler.removeCallbacks(it) }
    val runnable = Runnable { txtStatusBanner.visibility = View.GONE }
    hideStatusRunnable = runnable
    handler.postDelayed(runnable, 2800L)
  }

  private fun inferMimeType(src: NativeSource): String? {
    val lower = src.url.lowercase(Locale.US)
    return when {
      src.streamType.equals("hls", ignoreCase = true) || lower.contains(".m3u8") ->
        MimeTypes.APPLICATION_M3U8
      src.streamType.equals("dash", ignoreCase = true) || lower.contains(".mpd") ->
        MimeTypes.APPLICATION_MPD
      lower.contains(".mkv") -> MimeTypes.VIDEO_MATROSKA
      lower.contains(".webm") -> MimeTypes.VIDEO_WEBM
      lower.contains(".mp4") || lower.contains(".m4v") -> MimeTypes.VIDEO_MP4
      else -> null
    }
  }

  private fun loadSource(
    index: Int,
    resumeOverrideSecs: Double,
    clearFailures: Boolean,
    minResumeSecs: Double = 10.0,
  ) {
    if (sources.isEmpty()) return
    if (clearFailures) failedSourceIndices.clear()
    hasAppliedInitialSeek = false
    hasWarnedUnsupportedAudio = false
    currentSourceIndex = index.coerceIn(0, sources.lastIndex)
    val src = sources[currentSourceIndex]

    updateSubtitleText()
    errorCard.visibility = View.GONE
    loadingSpinner.visibility = View.VISIBLE
    centerControls.visibility = View.INVISIBLE

    releasePlayer()

    val selector = DefaultTrackSelector(this).apply {
      val params = buildUponParameters()
        .setPreferredAudioLanguage(preferredAudioLang)
        .setExceedAudioConstraintsIfNecessary(true)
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

    val combinedSubtitles = buildList {
      val selectedOnline = onlineSubtitles.firstOrNull { it.url == selectedOnlineSubUrl }
      if (selectedOnline != null) add(selectedOnline)
      addAll(src.subtitles)
      for (onSub in onlineSubtitles) {
        if (onSub.url != selectedOnlineSubUrl && none { it.url == onSub.url }) {
          add(onSub)
        }
      }
    }

    val subtitleConfigs = combinedSubtitles.mapIndexed { idx, sub ->
      val localFile = localSubtitleFiles[sub.url]
      val effectiveUri = if (localFile != null && localFile.exists()) {
        Uri.fromFile(localFile)
      } else {
        Uri.parse(sub.url)
      }
      val lower = (localFile?.name ?: sub.url).lowercase(Locale.US)
      val mime = if (lower.contains(".vtt")) MimeTypes.TEXT_VTT else if (lower.contains(".srt") || sub.url.contains("strem.io")) MimeTypes.APPLICATION_SUBRIP else MimeTypes.TEXT_VTT
      val builder = MediaItem.SubtitleConfiguration.Builder(effectiveUri)
        .setMimeType(mime)
        .setLabel(sub.label)
      if (sub.lang.isNotBlank()) {
        builder.setLanguage(sub.lang)
      }
      val shouldSelect = (selectedOnlineSubUrl != null && sub.url == selectedOnlineSubUrl) ||
        (selectedOnlineSubUrl == null && idx == 0 && audioPreference.equals("sub", ignoreCase = true))
      if (shouldSelect) {
        builder.setSelectionFlags(C.SELECTION_FLAG_DEFAULT)
      }
      builder.build()
    }

    val itemBuilder = MediaItem.Builder()
      .setUri(src.url)
      .setSubtitleConfigurations(subtitleConfigs)
    inferMimeType(src)?.let { itemBuilder.setMimeType(it) }

    val extensionMode = if (preferFfmpegAudio) {
      DefaultRenderersFactory.EXTENSION_RENDERER_MODE_PREFER
    } else {
      DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON
    }
    val renderersFactory = DefaultRenderersFactory(this)
      .setExtensionRendererMode(extensionMode)
      .setEnableDecoderFallback(true)

    val audioAttributes = AudioAttributes.Builder()
      .setUsage(C.USAGE_MEDIA)
      .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
      .build()

    val exo = ExoPlayer.Builder(this, renderersFactory)
      .setAudioAttributes(audioAttributes, true)
      .setMediaSourceFactory(mediaSourceFactory)
      .setTrackSelector(selector)
      .setSeekBackIncrementMs(SEEK_INCREMENT_MS)
      .setSeekForwardIncrementMs(SEEK_INCREMENT_MS)
      .build()

    player = exo
    playerView.player = exo
    applySubtitleAppearance()
    exo.setPlaybackSpeed(currentSpeed)

    exo.addListener(object : Player.Listener {
      override fun onPlaybackStateChanged(state: Int) {
        when (state) {
          Player.STATE_BUFFERING -> {
            loadingSpinner.visibility = View.VISIBLE
            centerControls.visibility = View.INVISIBLE
          }
          Player.STATE_READY -> {
            transientRetriesPerSource[currentSourceIndex] = 0
            loadingSpinner.visibility = View.GONE
            centerControls.visibility = View.VISIBLE
            errorCard.visibility = View.GONE
            if (!hasAppliedInitialSeek && resumeOverrideSecs >= minResumeSecs && exo.duration > 0L) {
              val targetMs = (resumeOverrideSecs * 1000.0).toLong()
                .coerceAtMost((exo.duration - 2000L).coerceAtLeast(0L))
              if (targetMs > 0L) {
                exo.seekTo(targetMs)
              }
              hasAppliedInitialSeek = true
            }
            updateProgressUi()
            updatePlayPauseIcons(exo.isPlaying)
            snapshotProgress()
            scheduleHudAutoHide()
          }
          Player.STATE_ENDED -> {
            loadingSpinner.visibility = View.GONE
            centerControls.visibility = View.VISIBLE
            playbackEnded = true
            snapshotProgress()
            if (sleepTimerEndOfEpisode) {
              sleepTimerEndOfEpisode = false
              updateSleepPillText()
              showOsd("Sleep timer: Episode finished")
              finishWithProgress(null)
            } else if (hasNextEpisode && !nextEpisodeKey.isNullOrBlank()) {
              startUpNextCountdown()
            } else {
              finishWithProgress(null)
            }
          }
          Player.STATE_IDLE -> Unit
        }
      }

      override fun onIsPlayingChanged(isPlaying: Boolean) {
        updatePlayPauseIcons(isPlaying)
        if (isPlaying) {
          loadingSpinner.visibility = View.GONE
          centerControls.visibility = View.VISIBLE
          errorCard.visibility = View.GONE
          scheduleHudAutoHide()
        } else {
          cancelHudAutoHide()
        }
        snapshotProgress()
      }

      override fun onTracksChanged(tracks: Tracks) {
        if (!hasWarnedUnsupportedAudio) {
          val audioGroups = tracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO }
          if (audioGroups.isNotEmpty() && audioGroups.none { it.isSupported }) {
            hasWarnedUnsupportedAudio = true
            val codecs = unsupportedAudioCodecsSummary(tracks)
            showStatusBanner("Audio codec unsupported ($codecs) — try External Player")
          }
        }
      }

      override fun onPlayerError(error: PlaybackException) {
        loadingSpinner.visibility = View.GONE
        centerControls.visibility = View.INVISIBLE
        snapshotProgress()
        val retries = transientRetriesPerSource[currentSourceIndex] ?: 0
        if (retries < 2 && isTransientNetworkError(error)) {
          val nextTry = retries + 1
          transientRetriesPerSource[currentSourceIndex] = nextTry
          showStatusBanner("Network drop — reconnecting ($nextTry/2)...")
          loadingSpinner.visibility = View.VISIBLE
          transientRetryRunnable?.let { handler.removeCallbacks(it) }
          val retryTask = Runnable {
            loadSource(
              currentSourceIndex,
              resumeOverrideSecs = lastKnownPosSecs,
              clearFailures = false,
              minResumeSecs = 1.0,
            )
          }
          transientRetryRunnable = retryTask
          handler.postDelayed(retryTask, 1400L * nextTry)
          return
        }

        failedSourceIndices.add(currentSourceIndex)
        val nextIndex = sources.indices.firstOrNull { !failedSourceIndices.contains(it) }
        if (nextIndex != null) {
          showStatusBanner("Source ${currentSourceIndex + 1} failed — trying ${nextIndex + 1}/${sources.size}...")
          loadSource(nextIndex, resumeOverrideSecs = lastKnownPosSecs, clearFailures = false, minResumeSecs = 2.0)
          return
        }
        val codeName = error.errorCodeName
        val detail = error.cause?.message ?: error.message ?: "Unable to play stream"
        txtErrorMsg.text = "$codeName: $detail"
        errorCard.visibility = View.VISIBLE
        setHudVisible(true)
      }
    })

    exo.setMediaItem(itemBuilder.build())
    exo.prepare()
    exo.playWhenReady = true
  }

  private fun showDialogWithHudHold(builder: AlertDialog.Builder) {
    isDialogOpen = true
    cancelHudAutoHide()
    val dialog = builder.create()
    dialog.setOnDismissListener {
      isDialogOpen = false
      scheduleHudAutoHide()
    }
    dialog.show()
  }

  private fun showSourcePickerDialog() {
    if (sources.isEmpty()) return
    val items = sources.mapIndexed { idx, s ->
      val mark = if (idx == currentSourceIndex) "● " else ""
      val qual = if (s.quality.isNotBlank()) " [${s.quality}]" else ""
      val shortLabel = if (s.label.length > 72) s.label.take(69) + "..." else s.label
      "$mark$shortLabel$qual"
    }.toTypedArray()

    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle("Select Source")
        .setSingleChoiceItems(items, currentSourceIndex) { dialog, which ->
          dialog.dismiss()
          if (which != currentSourceIndex) {
            snapshotProgress()
            failedSourceIndices.remove(which)
            loadSource(which, resumeOverrideSecs = lastKnownPosSecs, clearFailures = false, minResumeSecs = 2.0)
          }
        }
        .setNegativeButton("Cancel", null)
    )
  }

  private fun showEpisodesDialog() {
    if (episodes.isEmpty()) return
    val currentIdx = episodes.indexOfFirst { it.episodeKey == episodeKey }.coerceAtLeast(0)
    val labels = episodes.map { ep ->
      val prefix = when {
        ep.episodeKey == episodeKey -> "▶ "
        ep.completed -> "✓ "
        else -> ""
      }
      val pct = if (!ep.completed && ep.durationSecs > 0.0) {
        val p = ((ep.positionSecs / ep.durationSecs) * 100.0).toInt().coerceIn(0, 99)
        if (p >= 2) " ($p%)" else ""
      } else {
        ""
      }
      val badge = ep.displayLabel.ifBlank { ep.episodeKey }
      val titlePart = if (ep.title.isBlank() || ep.title.equals(badge, ignoreCase = true)) {
        ""
      } else {
        " · ${ep.title}"
      }
      "$prefix$badge$titlePart$pct"
    }.toTypedArray()

    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle("Episodes")
        .setSingleChoiceItems(labels, currentIdx) { dialog, which ->
          dialog.dismiss()
          val picked = episodes.getOrNull(which) ?: return@setSingleChoiceItems
          if (picked.episodeKey != episodeKey) {
            triggerEpisodeSwitch(picked.episodeKey)
          }
        }
        .setNegativeButton("Close", null)
    )
  }

  private fun showSpeedDialog() {
    val labels = SPEED_OPTIONS.map { sp ->
      if (sp == 1.0f) "1x (Normal)" else "${sp}x"
    }.toTypedArray()
    val checked = SPEED_OPTIONS.indexOfFirst { it == currentSpeed }.coerceAtLeast(2)

    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle("Playback Speed")
        .setSingleChoiceItems(labels, checked) { dialog, which ->
          currentSpeed = SPEED_OPTIONS[which]
          player?.setPlaybackSpeed(currentSpeed)
          val text = if (currentSpeed == 1.0f) "1x" else "${currentSpeed}x"
          txtSpeedPill.text = text
          showOsd("Speed: $text")
          dialog.dismiss()
        }
        .setNegativeButton("Cancel", null)
    )
  }

  private fun showTracksDialog() {
    val decoderLabel = if (preferFfmpegAudio) "Prefer FFmpeg" else "Auto (Hardware + FFmpeg)"
    val offsetSec = subtitleOffsetMs / 1000.0
    val offsetLabel = if (subtitleOffsetMs == 0L) {
      "0.0s"
    } else if (subtitleOffsetMs > 0L) {
      String.format(Locale.US, "+%.1fs", offsetSec)
    } else {
      String.format(Locale.US, "%.1fs", offsetSec)
    }
    val options = arrayOf(
      "Audio Track",
      "Subtitles (Track)",
      "Search Online Subtitles (OpenSubtitles)",
      "Subtitle Timing Sync ($offsetLabel)",
      "Subtitle Style & Controls",
      "Video Quality",
      "Audio Decoder: $decoderLabel",
    )
    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle("Tracks & Quality")
        .setItems(options) { _, which ->
          when (which) {
            0 -> showTrackTypeDialog(C.TRACK_TYPE_AUDIO, "Audio Track", allowDisable = false)
            1 -> showTrackTypeDialog(C.TRACK_TYPE_TEXT, "Subtitles", allowDisable = true)
            2 -> fetchAndShowOnlineSubtitlesDialog()
            3 -> showSubtitleTimingDialog()
            4 -> showSubtitleSettingsDialog()
            5 -> showTrackTypeDialog(C.TRACK_TYPE_VIDEO, "Video Quality", allowDisable = false)
            6 -> {
              preferFfmpegAudio = !preferFfmpegAudio
              getSharedPreferences(PLAYER_PREFS_NAME, Context.MODE_PRIVATE).edit()
                .putBoolean("prefer_ffmpeg_audio", preferFfmpegAudio)
                .apply()
              snapshotProgress()
              showOsd(
                if (preferFfmpegAudio) "Audio Decoder: Prefer FFmpeg" else "Audio Decoder: Auto"
              )
              loadSource(
                currentSourceIndex,
                resumeOverrideSecs = lastKnownPosSecs,
                clearFailures = false,
                minResumeSecs = 2.0,
              )
            }
          }
        }
        .setNegativeButton("Close", null)
    )
  }

  private fun loadSubtitlePrefs() {
    val prefs = getSharedPreferences(SUBTITLE_PREFS_NAME, Context.MODE_PRIVATE)
    subtitleSizeIdx = prefs.getInt("size_idx", 2).coerceIn(0, SUBTITLE_SIZES.lastIndex)
    subtitleBgIdx = prefs.getInt("bg_idx", 0).coerceIn(0, SUBTITLE_BACKGROUNDS.lastIndex)
    subtitleColorIdx = prefs.getInt("color_idx", 0).coerceIn(0, SUBTITLE_COLORS.lastIndex)
    subtitleEdgeIdx = prefs.getInt("edge_idx", 0).coerceIn(0, SUBTITLE_EDGES.lastIndex)
    subtitlePosIdx = prefs.getInt("pos_idx", 1).coerceIn(0, SUBTITLE_POSITIONS.lastIndex)
    subtitleFontIdx = prefs.getInt("font_idx", 0).coerceIn(0, SUBTITLE_FONTS.lastIndex)
    subtitleOverrideEmbedded = prefs.getBoolean("override_embedded", true)
  }

  private fun saveSubtitlePrefs() {
    getSharedPreferences(SUBTITLE_PREFS_NAME, Context.MODE_PRIVATE).edit()
      .putInt("size_idx", subtitleSizeIdx)
      .putInt("bg_idx", subtitleBgIdx)
      .putInt("color_idx", subtitleColorIdx)
      .putInt("edge_idx", subtitleEdgeIdx)
      .putInt("pos_idx", subtitlePosIdx)
      .putInt("font_idx", subtitleFontIdx)
      .putBoolean("override_embedded", subtitleOverrideEmbedded)
      .apply()
  }

  private fun applySubtitleAppearance() {
    val subView = playerView.subtitleView ?: return
    val sizeFraction = SUBTITLE_SIZES.getOrElse(subtitleSizeIdx) { SUBTITLE_SIZES[2] }.second
    val bgColor = SUBTITLE_BACKGROUNDS.getOrElse(subtitleBgIdx) { SUBTITLE_BACKGROUNDS[0] }.second
    val fgColor = SUBTITLE_COLORS.getOrElse(subtitleColorIdx) { SUBTITLE_COLORS[0] }.second
    val edgeType = SUBTITLE_EDGES.getOrElse(subtitleEdgeIdx) { SUBTITLE_EDGES[0] }.second
    val bottomPad = SUBTITLE_POSITIONS.getOrElse(subtitlePosIdx) { SUBTITLE_POSITIONS[1] }.second
    val typeface = SUBTITLE_FONTS.getOrElse(subtitleFontIdx) { SUBTITLE_FONTS[0] }.second

    // Disable embedded cue styles & font sizes when override is enabled so
    // transparent background and user font size apply to styled VTT/ASS cues.
    subView.setApplyEmbeddedStyles(!subtitleOverrideEmbedded)
    subView.setApplyEmbeddedFontSizes(!subtitleOverrideEmbedded)
    subView.setStyle(
      CaptionStyleCompat(
        fgColor,
        bgColor,
        Color.TRANSPARENT,
        edgeType,
        Color.BLACK,
        typeface,
      )
    )
    subView.setFractionalTextSize(sizeFraction)
    subView.setBottomPaddingFraction(bottomPad)
    subView.invalidate()
  }

  private fun showSubtitleChoiceDialog(
    title: String,
    labels: Array<String>,
    selectedIdx: Int,
    onPicked: (Int) -> Unit,
  ) {
    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle(title)
        .setSingleChoiceItems(labels, selectedIdx) { dialog, which ->
          onPicked(which)
          saveSubtitlePrefs()
          applySubtitleAppearance()
          dialog.dismiss()
          showSubtitleSettingsDialog()
        }
        .setNegativeButton("Back") { _, _ -> showSubtitleSettingsDialog() }
    )
  }

  private fun showSubtitleSettingsDialog() {
    val options = arrayOf(
      "Font Size: ${SUBTITLE_SIZES[subtitleSizeIdx].first}",
      "Background: ${SUBTITLE_BACKGROUNDS[subtitleBgIdx].first}",
      "Text Color: ${SUBTITLE_COLORS[subtitleColorIdx].first}",
      "Edge / Outline: ${SUBTITLE_EDGES[subtitleEdgeIdx].first}",
      "Vertical Position: ${SUBTITLE_POSITIONS[subtitlePosIdx].first}",
      "Font Style: ${SUBTITLE_FONTS[subtitleFontIdx].first}",
      "Override Embedded Cue Styles: ${if (subtitleOverrideEmbedded) "On" else "Off"}",
      "Reset Subtitle Defaults",
    )
    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle("Subtitle Style & Controls")
        .setItems(options) { _, which ->
          when (which) {
            0 -> showSubtitleChoiceDialog(
              "Subtitle Font Size",
              SUBTITLE_SIZES.map { it.first }.toTypedArray(),
              subtitleSizeIdx,
            ) { idx ->
              subtitleSizeIdx = idx
              showOsd("Subtitle Size: ${SUBTITLE_SIZES[idx].first}")
            }
            1 -> showSubtitleChoiceDialog(
              "Subtitle Background",
              SUBTITLE_BACKGROUNDS.map { it.first }.toTypedArray(),
              subtitleBgIdx,
            ) { idx ->
              subtitleBgIdx = idx
              showOsd("Background: ${SUBTITLE_BACKGROUNDS[idx].first}")
            }
            2 -> showSubtitleChoiceDialog(
              "Subtitle Text Color",
              SUBTITLE_COLORS.map { it.first }.toTypedArray(),
              subtitleColorIdx,
            ) { idx ->
              subtitleColorIdx = idx
              showOsd("Color: ${SUBTITLE_COLORS[idx].first}")
            }
            3 -> showSubtitleChoiceDialog(
              "Subtitle Edge Style",
              SUBTITLE_EDGES.map { it.first }.toTypedArray(),
              subtitleEdgeIdx,
            ) { idx ->
              subtitleEdgeIdx = idx
              showOsd("Edge: ${SUBTITLE_EDGES[idx].first}")
            }
            4 -> showSubtitleChoiceDialog(
              "Subtitle Vertical Position",
              SUBTITLE_POSITIONS.map { it.first }.toTypedArray(),
              subtitlePosIdx,
            ) { idx ->
              subtitlePosIdx = idx
              showOsd("Position: ${SUBTITLE_POSITIONS[idx].first}")
            }
            5 -> showSubtitleChoiceDialog(
              "Subtitle Font Style",
              SUBTITLE_FONTS.map { it.first }.toTypedArray(),
              subtitleFontIdx,
            ) { idx ->
              subtitleFontIdx = idx
              showOsd("Font: ${SUBTITLE_FONTS[idx].first}")
            }
            6 -> {
              subtitleOverrideEmbedded = !subtitleOverrideEmbedded
              saveSubtitlePrefs()
              applySubtitleAppearance()
              showOsd("Override Embedded: ${if (subtitleOverrideEmbedded) "On" else "Off"}")
              showSubtitleSettingsDialog()
            }
            7 -> {
              subtitleSizeIdx = 2
              subtitleBgIdx = 0
              subtitleColorIdx = 0
              subtitleEdgeIdx = 0
              subtitlePosIdx = 1
              subtitleFontIdx = 0
              subtitleOverrideEmbedded = true
              saveSubtitlePrefs()
              applySubtitleAppearance()
              showOsd("Subtitles reset to defaults")
            }
          }
        }
        .setNegativeButton("Done", null)
    )
  }

  private data class TrackChoice(
    val label: String,
    val group: Tracks.Group?,
    val trackIndex: Int,
    val isDisable: Boolean,
    val isSelected: Boolean,
  )

  private fun formatAudioCodec(mimeType: String?): String {
    return when (mimeType) {
      MimeTypes.AUDIO_AC3 -> "AC-3"
      MimeTypes.AUDIO_E_AC3 -> "E-AC-3"
      MimeTypes.AUDIO_E_AC3_JOC -> "E-AC-3 Atmos"
      MimeTypes.AUDIO_DTS -> "DTS"
      MimeTypes.AUDIO_DTS_HD -> "DTS-HD"
      MimeTypes.AUDIO_TRUEHD -> "TrueHD"
      MimeTypes.AUDIO_AAC -> "AAC"
      MimeTypes.AUDIO_OPUS -> "Opus"
      MimeTypes.AUDIO_FLAC -> "FLAC"
      MimeTypes.AUDIO_MPEG -> "MP3"
      MimeTypes.AUDIO_VORBIS -> "Vorbis"
      MimeTypes.AUDIO_ALAC -> "ALAC"
      else -> mimeType?.substringAfter('/')?.uppercase(Locale.US) ?: "Unknown"
    }
  }

  private fun formatChannelLayout(channelCount: Int): String? {
    return when (channelCount) {
      1 -> "Mono"
      2 -> "2.0"
      6 -> "5.1"
      8 -> "7.1"
      in 3..32 -> "${channelCount}ch"
      else -> null
    }
  }

  private fun unsupportedAudioCodecsSummary(tracks: Tracks): String {
    val codecs = linkedSetOf<String>()
    for (group in tracks.groups) {
      if (group.type != C.TRACK_TYPE_AUDIO) continue
      for (i in 0 until group.length) {
        if (!group.isTrackSupported(i)) {
          codecs.add(formatAudioCodec(group.getTrackFormat(i).sampleMimeType))
        }
      }
    }
    return if (codecs.isEmpty()) "Unknown" else codecs.joinToString(", ")
  }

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
          C.TRACK_TYPE_AUDIO -> {
            val name = fmt.label?.takeIf { it.isNotBlank() }
            val lang = fmt.language?.takeIf { it.isNotBlank() }
            val codec = formatAudioCodec(fmt.sampleMimeType)
            val layout = formatChannelLayout(fmt.channelCount)
            listOfNotNull(name ?: lang, codec, layout)
              .joinToString(" · ")
              .ifBlank { "Track ${choices.size}" }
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
      val audioGroups = if (trackType == C.TRACK_TYPE_AUDIO) {
        exo.currentTracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO }
      } else {
        emptyList()
      }
      if (audioGroups.isNotEmpty() && audioGroups.none { it.isSupported }) {
        val codecs = unsupportedAudioCodecsSummary(exo.currentTracks)
        Toast.makeText(
          this,
          "Audio track unsupported ($codecs) — try External Player",
          Toast.LENGTH_LONG
        ).show()
      } else {
        Toast.makeText(this, "No alternate $title tracks available", Toast.LENGTH_SHORT).show()
      }
      return
    }

    val labels = choices.map { it.label }.toTypedArray()
    val checked = choices.indexOfFirst { it.isSelected }.coerceAtLeast(0)

    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle(title)
        .setSingleChoiceItems(labels, checked) { dialog, which ->
          val picked = choices[which]
          val builder = selector.buildUponParameters().clearOverridesOfType(trackType)
          when {
            picked.isDisable -> builder.setTrackTypeDisabled(trackType, true)
            picked.group == null -> builder.setTrackTypeDisabled(trackType, false)
            else -> {
              builder.setTrackTypeDisabled(trackType, false)
              builder.addOverride(TrackSelectionOverride(picked.group.mediaTrackGroup, picked.trackIndex))
            }
          }
          selector.setParameters(builder.build())
          showOsd("$title: ${picked.label}")
          dialog.dismiss()
        }
        .setNegativeButton("Cancel", null)
    )
  }

  private fun isTransientNetworkError(error: PlaybackException): Boolean {
    return when (error.errorCode) {
      PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
      PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT,
      PlaybackException.ERROR_CODE_TIMEOUT,
      PlaybackException.ERROR_CODE_IO_UNSPECIFIED -> true
      else -> false
    }
  }

  private fun updateSleepPillText() {
    btnSleep.text = when {
      sleepTimerEndOfEpisode -> "Sleep: End"
      sleepTimerRemainingSecs > 0 -> {
        val mins = (sleepTimerRemainingSecs + 59) / 60
        "Sleep: ${mins}m"
      }
      else -> "Sleep"
    }
  }

  private fun showSleepTimerDialog() {
    val options = arrayOf(
      "Off",
      "15 Minutes",
      "30 Minutes",
      "45 Minutes",
      "60 Minutes",
      "End of Episode",
    )
    val checked = when {
      sleepTimerEndOfEpisode -> 5
      sleepTimerRemainingSecs in 1..900 -> 1
      sleepTimerRemainingSecs in 901..1800 -> 2
      sleepTimerRemainingSecs in 1801..2700 -> 3
      sleepTimerRemainingSecs > 2700 -> 4
      else -> 0
    }
    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle("Sleep Timer")
        .setSingleChoiceItems(options, checked) { dialog, which ->
          dialog.dismiss()
          sleepTimerRunnable?.let { handler.removeCallbacks(it) }
          sleepTimerRunnable = null
          when (which) {
            0 -> {
              sleepTimerRemainingSecs = 0
              sleepTimerEndOfEpisode = false
              showOsd("Sleep Timer: Off")
            }
            5 -> {
              sleepTimerRemainingSecs = 0
              sleepTimerEndOfEpisode = true
              showOsd("Sleep Timer: End of Episode")
            }
            else -> {
              val mins = when (which) {
                1 -> 15
                2 -> 30
                3 -> 45
                else -> 60
              }
              sleepTimerEndOfEpisode = false
              sleepTimerRemainingSecs = mins * 60
              startSleepTimerTick()
              showOsd("Sleep Timer: $mins min")
            }
          }
          updateSleepPillText()
        }
        .setNegativeButton("Cancel", null)
    )
  }

  private fun startSleepTimerTick() {
    val runnable = object : Runnable {
      override fun run() {
        if (sleepTimerRemainingSecs <= 0) return
        sleepTimerRemainingSecs -= 1
        updateSleepPillText()
        if (sleepTimerRemainingSecs <= 0) {
          player?.pause()
          updatePlayPauseIcons(false)
          setHudVisible(true)
          showOsd("Sleep timer paused playback")
        } else {
          handler.postDelayed(this, 1000L)
        }
      }
    }
    sleepTimerRunnable = runnable
    handler.postDelayed(runnable, 1000L)
  }

  private fun startUpNextCountdown() {
    val nextKey = nextEpisodeKey ?: return
    cancelUpNextCountdown()
    upNextCountdownSecs = 5
    val nextEpObj = episodes.firstOrNull { it.episodeKey == nextKey }
    txtUpNextTitle.text = nextEpObj?.let {
      val badge = it.displayLabel.ifBlank { it.episodeKey }
      if (it.title.isNotBlank() && !it.title.equals(badge, ignoreCase = true)) "$badge · ${it.title}" else badge
    } ?: nextEpisodeLabel
    txtUpNextCountdown.text = "UP NEXT IN 5S"
    btnSkipInterval.visibility = View.GONE
    upNextCard.visibility = View.VISIBLE

    val tick = object : Runnable {
      override fun run() {
        if (upNextCountdownSecs <= 0) return
        upNextCountdownSecs -= 1
        if (upNextCountdownSecs <= 0) {
          upNextCard.visibility = View.GONE
          triggerEpisodeSwitch(nextKey)
        } else {
          txtUpNextCountdown.text = "UP NEXT IN ${upNextCountdownSecs}S"
          handler.postDelayed(this, 1000L)
        }
      }
    }
    upNextRunnable = tick
    handler.postDelayed(tick, 1000L)
  }

  private fun cancelUpNextCountdown() {
    upNextRunnable?.let { handler.removeCallbacks(it) }
    upNextRunnable = null
    upNextCountdownSecs = -1
    upNextCard.visibility = View.GONE
  }

  private fun triggerEpisodeSwitch(targetEpisodeKey: String) {
    if (isSwitchingEpisodeInPlace || targetEpisodeKey.isBlank()) return
    cancelUpNextCountdown()
    snapshotProgress()
    val pct = if (lastKnownDurSecs > 0.0) (lastKnownPosSecs / lastKnownDurSecs) * 100.0 else 0.0
    val completedCurrent = playbackEnded || (lastKnownDurSecs > 0.0 && pct >= scrobbleThreshold)
    if (episodeKey.isNotBlank()) {
      MainActivity.reportIntermediateEpisodeProgress(
        episodeKey = episodeKey,
        positionSecs = lastKnownPosSecs,
        durationSecs = lastKnownDurSecs,
        completed = completedCurrent,
      )
    }

    isSwitchingEpisodeInPlace = true
    loadingSpinner.visibility = View.VISIBLE
    centerControls.visibility = View.INVISIBLE
    player?.pause()
    showStatusBanner("Loading next episode...")

    var settled = false
    val timeoutTask = Runnable {
      if (settled) return@Runnable
      settled = true
      isSwitchingEpisodeInPlace = false
      finishWithProgress(targetEpisodeKey)
    }
    handler.postDelayed(timeoutTask, 9000L)

    MainActivity.requestEpisodePayload(targetEpisodeKey) { ok, payloadJson ->
      handler.post {
        if (settled || isFinishing || isDestroyed) return@post
        settled = true
        handler.removeCallbacks(timeoutTask)
        isSwitchingEpisodeInPlace = false
        if (ok && payloadJson.isNotBlank() && parsePayload(payloadJson)) {
          switchedEpisodeInPlace = true
          setupHeaderAndButtons()
          loadSource(currentSourceIndex, resumeOverrideSecs = resumeSecs, clearFailures = true)
          maybeFetchOnlineSkipIntervals()
          maybeAutoAttachOnlineSubtitles()
        } else {
          finishWithProgress(targetEpisodeKey)
        }
      }
    }
  }

  private fun maybeFetchOnlineSkipIntervals() {
    if (skipIntervals.isNotEmpty() || !imdbId.startsWith("tt")) return
    val isEpisodic = episodeKey.isNotBlank() || mediaCategory == "series" || mediaCategory == "anime"
    if (isEpisodic && episodeNumber <= 0) return
    val targetImdb = imdbId
    val targetSeason = seasonNumber.coerceAtLeast(1)
    val targetEpisode = episodeNumber
    val targetEpKey = episodeKey

    Thread {
      try {
        val url = if (isEpisodic) {
          "https://api.theintrodb.org/v2/media?imdb_id=$targetImdb&season=$targetSeason&episode=$targetEpisode"
        } else {
          "https://api.theintrodb.org/v2/media?imdb_id=$targetImdb"
        }
        val req = Request.Builder()
          .url(url)
          .header("User-Agent", "WinStream/0.5")
          .build()
        sidecarHttp.newCall(req).execute().use { resp ->
          if (!resp.isSuccessful) return@Thread
          val body = JSONObject(resp.body.string())
          val parsed = mutableListOf<NativeSkipInterval>()
          fun collectSection(key: String, label: String, allowOpenEnd: Boolean) {
            val arr = body.optJSONArray(key) ?: return
            for (i in 0 until arr.length()) {
              val obj = arr.optJSONObject(i) ?: continue
              val startMs = if (obj.isNull("start_ms")) {
                if (!allowOpenEnd) 0.0 else -1.0
              } else {
                obj.optDouble("start_ms", -1.0)
              }
              if (startMs < 0.0) continue
              val startSecs = startMs / 1000.0
              val endSecs = if (!obj.isNull("end_ms")) {
                obj.optDouble("end_ms", -1.0) / 1000.0
              } else if (allowOpenEnd) {
                if (lastKnownDurSecs > startSecs + 5.0) lastKnownDurSecs else startSecs + 180.0
              } else {
                -1.0
              }
              if (endSecs > startSecs + 2.5) {
                parsed.add(NativeSkipInterval(label = label, startSecs = startSecs, endSecs = endSecs))
              }
            }
          }
          collectSection("recap", "Skip Recap", false)
          collectSection("intro", "Skip Intro", false)
          collectSection("credits", "Skip Credits", true)
          if (parsed.isNotEmpty()) {
            parsed.sortBy { it.startSecs }
            handler.post {
              if (!isFinishing && !isDestroyed && episodeKey == targetEpKey && skipIntervals.isEmpty()) {
                skipIntervals.addAll(parsed)
              }
            }
          }
        }
      } catch (_: Exception) {
      }
    }.apply {
      isDaemon = true
      start()
    }
  }

  private fun mapOpenSubLang(raw: String): Pair<String, String> {
    return when (raw.trim().lowercase(Locale.US)) {
      "eng", "en" -> "en" to "English"
      "hin", "hi" -> "hi" to "Hindi"
      "tam", "ta" -> "ta" to "Tamil"
      "tel", "te" -> "te" to "Telugu"
      "mal", "ml" -> "ml" to "Malayalam"
      "kan", "kn" -> "kn" to "Kannada"
      "ben", "bn" -> "bn" to "Bengali"
      "spa", "spn", "es" -> "es" to "Spanish"
      "fre", "fra", "fr" -> "fr" to "French"
      "ger", "deu", "de" -> "de" to "German"
      "ita", "it" -> "it" to "Italian"
      "por", "pob", "pt" -> "pt" to "Portuguese"
      "rus", "ru" -> "ru" to "Russian"
      "jpn", "ja" -> "ja" to "Japanese"
      "kor", "ko" -> "ko" to "Korean"
      "chi", "zho", "zh" -> "zh" to "Chinese"
      "ara", "ar" -> "ar" to "Arabic"
      "tur", "tr" -> "tr" to "Turkish"
      "ind", "id" -> "id" to "Indonesian"
      else -> raw.trim().lowercase(Locale.US) to raw.trim().uppercase(Locale.US)
    }
  }

  private fun fetchOpenSubtitlesSync(): List<NativeSubtitle> {
    if (!imdbId.startsWith("tt")) return emptyList()
    val isEpisodic = (episodeKey.isNotBlank() || mediaCategory == "series" || mediaCategory == "anime") && episodeNumber > 0
    val url = if (isEpisodic) {
      val s = seasonNumber.coerceAtLeast(1)
      "https://opensubtitles-v3.strem.io/subtitles/series/$imdbId:$s:$episodeNumber.json"
    } else {
      "https://opensubtitles-v3.strem.io/subtitles/movie/$imdbId.json"
    }
    val req = Request.Builder()
      .url(url)
      .header("User-Agent", "WinStream/0.5")
      .build()
    sidecarHttp.newCall(req).execute().use { resp ->
      if (!resp.isSuccessful) return emptyList()
      val root = JSONObject(resp.body.string())
      val arr = root.optJSONArray("subtitles") ?: return emptyList()
      val counts = mutableMapOf<String, Int>()
      val seen = mutableSetOf<String>()
      val pref = mapOpenSubLang(preferredSubtitleLang).first
      data class RankedSub(val rank: Int, val name: String, val variant: Int, val sub: NativeSubtitle)
      val out = mutableListOf<RankedSub>()
      for (i in 0 until arr.length()) {
        val obj = arr.optJSONObject(i) ?: continue
        val subUrl = obj.optString("url", "").trim()
        if (!subUrl.startsWith("https://", true) && !subUrl.startsWith("http://", true)) continue
        if (!seen.add(subUrl)) continue
        val (iso, name) = mapOpenSubLang(obj.optString("lang", "eng"))
        val nextCount = (counts[iso] ?: 0) + 1
        if (nextCount > 3) continue
        counts[iso] = nextCount
        val label = if (nextCount == 1) "$name (Online)" else "$name #$nextCount (Online)"
        val rank = when (iso) {
          pref -> 0
          "en" -> 1
          else -> 2
        }
        out.add(RankedSub(rank, name, nextCount, NativeSubtitle(url = subUrl, label = label, lang = iso)))
      }
      return out.sortedWith(compareBy<RankedSub> { it.rank }.thenBy { it.name }.thenBy { it.variant })
        .take(36)
        .map { it.sub }
    }
  }

  private fun cacheAndShiftSubtitleFile(subUrl: String, offsetMs: Long): File? {
    return try {
      val subsDir = File(cacheDir, "winstream_subs").apply { mkdirs() }
      val hash = MessageDigest.getInstance("SHA-256")
        .digest(subUrl.toByteArray())
        .take(10)
        .joinToString("") { "%02x".format(it) }
      val rawFile = File(subsDir, "raw_$hash.srt")
      if (!rawFile.exists() || rawFile.length() == 0L) {
        val req = Request.Builder()
          .url(subUrl)
          .header("User-Agent", DEFAULT_USER_AGENT)
          .build()
        sidecarHttp.newCall(req).execute().use { resp ->
          if (!resp.isSuccessful) return null
          rawFile.writeText(resp.body.string(), Charsets.UTF_8)
        }
      }
      val rawText = rawFile.readText(Charsets.UTF_8)
      val isVtt = rawText.trimStart().startsWith("WEBVTT", ignoreCase = true) ||
        subUrl.lowercase(Locale.US).contains(".vtt")
      val ext = if (isVtt) "vtt" else "srt"
      if (offsetMs == 0L) {
        val cleanFile = File(subsDir, "sub_${hash}_0.$ext")
        if (!cleanFile.exists()) cleanFile.writeText(rawText, Charsets.UTF_8)
        return cleanFile
      }
      val shiftedFile = File(subsDir, "sub_${hash}_${offsetMs}.$ext")
      shiftedFile.writeText(shiftSubtitleTimestamps(rawText, offsetMs), Charsets.UTF_8)
      shiftedFile
    } catch (_: Exception) {
      null
    }
  }

  private fun shiftSubtitleTimestamps(rawText: String, offsetMs: Long): String {
    if (offsetMs == 0L) return rawText
    val regex = Regex("(\\d{1,2}):(\\d{2}):(\\d{2})([,.])(\\d{3})\\s*-->\\s*(\\d{1,2}):(\\d{2}):(\\d{2})([,.])(\\d{3})")
    fun toMs(h: String, m: String, s: String, ms: String): Long {
      return h.toLong() * 3_600_000L + m.toLong() * 60_000L + s.toLong() * 1000L + ms.toLong()
    }
    fun formatMs(total: Long, sep: String): String {
      val clamped = total.coerceAtLeast(0L)
      val h = clamped / 3_600_000L
      val m = (clamped % 3_600_000L) / 60_000L
      val s = (clamped % 60_000L) / 1000L
      val ms = clamped % 1000L
      return String.format(Locale.US, "%02d:%02d:%02d%s%03d", h, m, s, sep, ms)
    }
    return regex.replace(rawText) { m ->
      val g = m.groupValues
      val start = toMs(g[1], g[2], g[3], g[5]) + offsetMs
      val end = (toMs(g[6], g[7], g[8], g[10]) + offsetMs).coerceAtLeast(start.coerceAtLeast(0L) + 100L)
      "${formatMs(start, g[4])} --> ${formatMs(end, g[9])}"
    }
  }

  private fun maybeAutoAttachOnlineSubtitles() {
    if (autoOnlineSubChecked || !imdbId.startsWith("tt")) return
    val src = sources.getOrNull(currentSourceIndex) ?: return
    if (src.subtitles.isNotEmpty()) return
    autoOnlineSubChecked = true
    val targetEpKey = episodeKey
    Thread {
      val fetched = runCatching { fetchOpenSubtitlesSync() }.getOrDefault(emptyList())
      if (fetched.isEmpty()) return@Thread
      val first = fetched.first()
      val cachedFile = cacheAndShiftSubtitleFile(first.url, subtitleOffsetMs)
      handler.post {
        if (isFinishing || isDestroyed || episodeKey != targetEpKey) return@post
        onlineSubtitles.clear()
        onlineSubtitles.addAll(fetched)
        if (cachedFile != null) {
          localSubtitleFiles[first.url] = cachedFile
        }
        if (audioPreference.equals("sub", ignoreCase = true)) {
          selectedOnlineSubUrl = first.url
          snapshotProgress()
          loadSource(
            currentSourceIndex,
            resumeOverrideSecs = lastKnownPosSecs,
            clearFailures = false,
            minResumeSecs = 1.0,
          )
          showOsd("Loaded ${first.label}")
        }
      }
    }.apply {
      isDaemon = true
      start()
    }
  }

  private fun fetchAndShowOnlineSubtitlesDialog() {
    if (!imdbId.startsWith("tt")) {
      showOsd("No IMDb ID linked for online subtitle lookup")
      return
    }
    if (onlineSubtitles.isNotEmpty()) {
      presentOnlineSubtitleChoices(onlineSubtitles)
      return
    }
    showOsd("Searching OpenSubtitles...")
    val targetEpKey = episodeKey
    Thread {
      val fetched = runCatching { fetchOpenSubtitlesSync() }.getOrDefault(emptyList())
      handler.post {
        if (isFinishing || isDestroyed || episodeKey != targetEpKey) return@post
        if (fetched.isEmpty()) {
          showOsd("No online subtitles found for this title")
          return@post
        }
        onlineSubtitles.clear()
        onlineSubtitles.addAll(fetched)
        presentOnlineSubtitleChoices(fetched)
      }
    }.apply {
      isDaemon = true
      start()
    }
  }

  private fun presentOnlineSubtitleChoices(tracks: List<NativeSubtitle>) {
    val labels = tracks.map { sub ->
      if (sub.url == selectedOnlineSubUrl) "● ${sub.label}" else sub.label
    }.toTypedArray()
    val checked = tracks.indexOfFirst { it.url == selectedOnlineSubUrl }
    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle("Online Subtitles (OpenSubtitles)")
        .setSingleChoiceItems(labels, checked) { dialog, which ->
          dialog.dismiss()
          val chosen = tracks.getOrNull(which) ?: return@setSingleChoiceItems
          showOsd("Downloading ${chosen.label}...")
          val targetEpKey = episodeKey
          Thread {
            val file = cacheAndShiftSubtitleFile(chosen.url, subtitleOffsetMs)
            handler.post {
              if (isFinishing || isDestroyed || episodeKey != targetEpKey) return@post
              if (file != null) {
                localSubtitleFiles[chosen.url] = file
              }
              selectedOnlineSubUrl = chosen.url
              trackSelector?.let { sel ->
                sel.setParameters(sel.buildUponParameters().setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false))
              }
              snapshotProgress()
              loadSource(
                currentSourceIndex,
                resumeOverrideSecs = lastKnownPosSecs,
                clearFailures = false,
                minResumeSecs = 1.0,
              )
              showOsd("Subtitle: ${chosen.label}")
            }
          }.start()
        }
        .setNegativeButton("Close", null)
    )
  }

  private fun showSubtitleTimingDialog() {
    val src = sources.getOrNull(currentSourceIndex)
    val allExternalSubs = buildList {
      if (src != null) addAll(src.subtitles)
      for (s in onlineSubtitles) {
        if (none { it.url == s.url }) add(s)
      }
    }
    if (allExternalSubs.isEmpty()) {
      showOsd("Timing offset requires external or online subtitles — search OpenSubtitles first")
      return
    }
    val offsetSec = subtitleOffsetMs / 1000.0
    val currentLabel = String.format(Locale.US, "%+.1fs", offsetSec)
    val options = arrayOf(
      "Earlier (-0.5s)",
      "Earlier (-2.0s)",
      "Reset to 0.0s",
      "Later (+0.5s)",
      "Later (+2.0s)",
    )
    showDialogWithHudHold(
      AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
        .setTitle("Subtitle Timing ($currentLabel)")
        .setItems(options) { _, which ->
          val nextOffset = when (which) {
            0 -> subtitleOffsetMs - 500L
            1 -> subtitleOffsetMs - 2000L
            2 -> 0L
            3 -> subtitleOffsetMs + 500L
            else -> subtitleOffsetMs + 2000L
          }.coerceIn(-60_000L, 60_000L)
          subtitleOffsetMs = nextOffset
          val label = String.format(Locale.US, "%+.1fs", nextOffset / 1000.0)
          showOsd("Applying subtitle sync $label...")
          val targetEpKey = episodeKey
          Thread {
            val updatedFiles = mutableMapOf<String, File>()
            val activeSubs = if (selectedOnlineSubUrl != null) {
              allExternalSubs.filter { it.url == selectedOnlineSubUrl }
            } else {
              allExternalSubs.take(4)
            }
            for (sub in activeSubs) {
              val f = cacheAndShiftSubtitleFile(sub.url, nextOffset)
              if (f != null) updatedFiles[sub.url] = f
            }
            handler.post {
              if (isFinishing || isDestroyed || episodeKey != targetEpKey) return@post
              localSubtitleFiles.putAll(updatedFiles)
              snapshotProgress()
              loadSource(
                currentSourceIndex,
                resumeOverrideSecs = lastKnownPosSecs,
                clearFailures = false,
                minResumeSecs = 1.0,
              )
              showOsd("Subtitle Sync: $label")
            }
          }.start()
        }
        .setNegativeButton("Close", null)
    )
  }

  private fun openCurrentInExternalPlayer() {
    val src = sources.getOrNull(currentSourceIndex) ?: return
    val mime = inferMimeType(src) ?: "video/*"
    try {
      val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(Uri.parse(src.url), mime)
        putExtra("title", if (episodeKey.isNotBlank()) "$mediaTitle $episodeKey" else mediaTitle)
        if (src.headers.isNotEmpty()) {
          val headerArray = src.headers.entries
            .flatMap { listOf(it.key, it.value) }
            .toTypedArray()
          putExtra("headers", headerArray)
        }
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
      if (switchedEpisodeInPlace && episodeKey.isNotBlank() && episodeKey != initialEpisodeKeyFromIntent) {
        putExtra(RESULT_FINAL_EPISODE_KEY, episodeKey)
      }
      if (!requestedNextEpisodeKey.isNullOrBlank()) {
        putExtra(RESULT_NEXT_EPISODE_KEY, requestedNextEpisodeKey)
      }
    }
    setResult(Activity.RESULT_OK, data)
    finish()
  }
}
