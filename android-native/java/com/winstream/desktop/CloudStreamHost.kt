package com.winstream.desktop

import android.content.Context
import android.util.Log
import com.lagradost.cloudstream3.APIHolder
import com.lagradost.cloudstream3.AnimeLoadResponse
import com.lagradost.cloudstream3.CloudStreamApp
import com.lagradost.cloudstream3.DubStatus
import com.lagradost.cloudstream3.LiveStreamLoadResponse
import com.lagradost.cloudstream3.MainAPI
import com.lagradost.cloudstream3.MainPageRequest
import com.lagradost.cloudstream3.MovieLoadResponse
import com.lagradost.cloudstream3.ShowStatus
import com.lagradost.cloudstream3.SubtitleFile
import com.lagradost.cloudstream3.TvSeriesLoadResponse
import com.lagradost.cloudstream3.TvType
import com.lagradost.cloudstream3.plugins.BasePlugin
import com.lagradost.cloudstream3.plugins.Plugin
import com.lagradost.cloudstream3.plugins.PluginManager
import com.lagradost.cloudstream3.utils.ExtractorLink
import com.lagradost.cloudstream3.utils.Qualities
import com.lagradost.cloudstream3.utils.extractorApis
import dalvik.system.PathClassLoader
import kotlinx.coroutines.withTimeout
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit
import java.util.zip.ZipFile

class CloudStreamHost(private val appContext: Context) {

    companion object {
        private const val TAG = "CloudStreamHost"
        const val ID_PREFIX = "cs3:"
        private const val MAX_MAIN_PAGES = 2
        private const val MAIN_PAGE_TIMEOUT_MS = 20_000L
        private const val LOAD_LINKS_TIMEOUT_MS = 30_000L
    }

    private val rootDir = File(appContext.filesDir, "cs3").apply { mkdirs() }
    private val pluginsDir = File(rootDir, "plugins").apply { mkdirs() }
    private val reposFile = File(rootDir, "repos.json")
    private val installedFile = File(rootDir, "installed.json")
    private val catalogCacheFile = File(rootDir, "catalog_cache.json")

    private val http = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(25, TimeUnit.SECONDS)
        .followRedirects(true)
        .followSslRedirects(true)
        .build()

    private val lock = Any()
    private val loadedPlugins = mutableMapOf<String, BasePlugin>()
    private val loadedApis = mutableMapOf<String, MainAPI>()
    private val loadedFilePaths = mutableMapOf<String, String>()

    init {
        CloudStreamApp.initContext(appContext)
    }

    fun close() {
        val names = synchronized(lock) { loadedPlugins.keys.toList() }
        names.forEach { runCatching { unloadPlugin(it) } }
        runCatching { http.dispatcher.executorService.shutdown() }
    }

    private fun stripPrefix(extensionId: String): String {
        return extensionId.removePrefix(ID_PREFIX).trim()
    }

    private fun sanitizeFileName(internalName: String): String {
        return internalName.replace(Regex("[^A-Za-z0-9._-]"), "_").ifBlank { "plugin" }
    }

    private fun cs3FileFor(internalName: String): File {
        return File(pluginsDir, "${sanitizeFileName(internalName)}.cs3")
    }

    private fun fetchString(url: String): String {
        val req = Request.Builder()
            .url(url)
            .header("User-Agent", "Mozilla/5.0 (Linux; Android 14) WinStream")
            .build()
        http.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) {
                throw IllegalStateException("HTTP ${resp.code} fetching $url")
            }
            return resp.body.string()
        }
    }

    private fun downloadToFile(url: String, dest: File) {
        val tmp = File(dest.parentFile, "${dest.name}.tmp")
        val req = Request.Builder()
            .url(url)
            .header("User-Agent", "Mozilla/5.0 (Linux; Android 14) WinStream")
            .build()
        http.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) {
                throw IllegalStateException("HTTP ${resp.code} downloading $url")
            }
            val body = resp.body
            tmp.outputStream().use { out ->
                body.byteStream().copyTo(out)
            }
        }
        if (dest.exists()) {
            dest.setWritable(true)
            if (!dest.delete()) {
                Log.w(TAG, "Could not delete existing ${dest.name}")
            }
        }
        if (!tmp.renameTo(dest)) {
            tmp.copyTo(dest, overwrite = true)
            tmp.delete()
        }
        // Mandatory on Android 14+ (API 34+) before PathClassLoader opens a DEX archive
        dest.setReadOnly()
    }

    private fun readJsonArray(file: File): JSONArray {
        if (!file.exists()) return JSONArray()
        return runCatching { JSONArray(file.readText()) }.getOrElse { JSONArray() }
    }

    private fun writeJsonArray(file: File, arr: JSONArray) {
        file.parentFile?.mkdirs()
        file.writeText(arr.toString())
    }

    private fun countPluginsInRepo(repoObj: JSONObject): Int {
        val lists = repoObj.optJSONArray("pluginLists") ?: return 0
        var total = 0
        for (i in 0 until lists.length()) {
            val listUrl = lists.optString(i, "").trim()
            if (listUrl.isEmpty()) continue
            val arr = runCatching { JSONArray(fetchString(listUrl)) }.getOrNull() ?: continue
            total += arr.length()
        }
        return total
    }

    private fun parseRepoObject(raw: String): JSONObject? {
        val trimmed = raw.trim()
        if (!trimmed.startsWith("{")) return null
        val obj = runCatching { JSONObject(trimmed) }.getOrNull() ?: return null
        val lists = obj.optJSONArray("pluginLists") ?: return null
        return if (lists.length() > 0) obj else null
    }

    fun tryAddRepo(url: String): String {
        val cleanUrl = url.trim()
        val raw = runCatching { fetchString(cleanUrl) }.getOrElse {
            return JSONObject().put("matched", false).toString()
        }
        val obj = parseRepoObject(raw) ?: return JSONObject().put("matched", false).toString()
        val name = obj.optString("name", "").trim().ifBlank {
            cleanUrl.substringAfter("://").substringBefore("/")
        }
        val now = System.currentTimeMillis()
        val count = countPluginsInRepo(obj)
        val repoEntry = JSONObject().apply {
            put("url", cleanUrl)
            put("name", name)
            put("addedAt", now)
            put("lastFetchedAt", now)
            put("lastError", JSONObject.NULL)
            put("extensionCount", count)
        }
        synchronized(lock) {
            val existing = readJsonArray(reposFile)
            val updated = JSONArray()
            for (i in 0 until existing.length()) {
                val item = existing.optJSONObject(i) ?: continue
                if (!item.optString("url").equals(cleanUrl, ignoreCase = true)) {
                    updated.put(item)
                }
            }
            updated.put(repoEntry)
            writeJsonArray(reposFile, updated)
        }
        return JSONObject()
            .put("matched", true)
            .put("repo", repoEntry)
            .toString()
    }

    fun testRepo(url: String): String {
        val cleanUrl = url.trim()
        val start = System.currentTimeMillis()
        val raw = runCatching { fetchString(cleanUrl) }.getOrElse {
            return JSONObject().put("matched", false).toString()
        }
        val obj = parseRepoObject(raw) ?: return JSONObject().put("matched", false).toString()
        val count = countPluginsInRepo(obj)
        val latency = (System.currentTimeMillis() - start).coerceAtLeast(1L)
        val result = JSONObject().apply {
            put("ok", count > 0)
            put("url", cleanUrl)
            put("extensionCount", count)
            put("latencyMs", latency)
            put("message", "CloudStream repo (${obj.optString("name", "CS3")}) — $count plugin(s)")
        }
        return JSONObject()
            .put("matched", true)
            .put("result", result)
            .toString()
    }

    fun listRepos(): String {
        return synchronized(lock) { readJsonArray(reposFile).toString() }
    }

    fun removeRepo(url: String): String {
        val cleanUrl = url.trim()
        var removed = false
        synchronized(lock) {
            val existing = readJsonArray(reposFile)
            val updated = JSONArray()
            for (i in 0 until existing.length()) {
                val item = existing.optJSONObject(i) ?: continue
                if (item.optString("url").equals(cleanUrl, ignoreCase = true)) {
                    removed = true
                } else {
                    updated.put(item)
                }
            }
            if (removed) writeJsonArray(reposFile, updated)
        }
        return JSONObject().put("removed", removed).toString()
    }

    private fun parseVersionInt(v: String?): Int {
        return v?.trim()?.toIntOrNull() ?: 0
    }

    private fun installedMap(): Map<String, JSONObject> {
        val arr = readJsonArray(installedFile)
        val map = linkedMapOf<String, JSONObject>()
        for (i in 0 until arr.length()) {
            val item = arr.optJSONObject(i) ?: continue
            val id = item.optString("id", "").trim()
            if (id.isNotEmpty()) map[id] = item
        }
        return map
    }

    fun fetchCatalog(): String {
        val repos = synchronized(lock) { readJsonArray(reposFile) }
        val installed = synchronized(lock) { installedMap() }
        val catalog = JSONArray()
        val seenIds = mutableSetOf<String>()
        val repoStats = mutableMapOf<String, Pair<Int, String>>()
        val nowMs = System.currentTimeMillis()

        for (r in 0 until repos.length()) {
            val repoObj = repos.optJSONObject(r) ?: continue
            val repoUrl = repoObj.optString("url", "").trim()
            if (repoUrl.isEmpty()) continue
            val repoManifest = runCatching { parseRepoObject(fetchString(repoUrl)) }.getOrNull() ?: continue
            val lists = repoManifest.optJSONArray("pluginLists") ?: continue
            var repoCount = 0
            var anyListOk = false
            for (l in 0 until lists.length()) {
                val listUrl = lists.optString(l, "").trim()
                if (listUrl.isEmpty()) continue
                val pluginsArr = runCatching { JSONArray(fetchString(listUrl)) }.getOrNull() ?: continue
                anyListOk = true
                for (p in 0 until pluginsArr.length()) {
                    val item = pluginsArr.optJSONObject(p) ?: continue
                    val internalName = item.optString("internalName", "").trim()
                        .ifBlank { item.optString("name", "").trim() }
                    val dlUrl = item.optString("url", "").trim()
                    if (internalName.isEmpty() || dlUrl.isEmpty()) continue
                    repoCount += 1
                    val id = "$ID_PREFIX$internalName"
                    if (!seenIds.add(id)) continue

                    val versionStr = item.opt("version")?.toString()?.trim().orEmpty().ifBlank { "1" }
                    val lang = item.optString("language", "en").trim().ifBlank { "en" }
                    val tvTypesArr = item.optJSONArray("tvTypes") ?: JSONArray()
                    var isNsfw = false
                    for (t in 0 until tvTypesArr.length()) {
                        if (tvTypesArr.optString(t, "").equals("NSFW", ignoreCase = true)) {
                            isNsfw = true
                        }
                    }

                    val inst = installed[id]
                    val instVer = inst?.optString("version", "")?.takeIf { it.isNotBlank() }
                    val updateAvail = inst != null &&
                        parseVersionInt(versionStr) > parseVersionInt(instVer)

                    val entry = JSONObject().apply {
                        put("id", id)
                        put("name", item.optString("name", internalName).ifBlank { internalName })
                        put("version", versionStr)
                        put("lang", lang)
                        put("iconUrl", item.optString("iconUrl", ""))
                        put("sourceCodeUrl", dlUrl)
                        put("baseUrl", item.optString("repositoryUrl", ""))
                        put("isNsfw", isNsfw)
                        put("hasCloudflare", false)
                        put("repoUrl", repoUrl)
                        put("installed", inst != null)
                        put("installedVersion", instVer ?: JSONObject.NULL)
                        put("updateAvailable", updateAvail)
                        put("kind", "cloudstream")
                        put("description", item.optString("description", ""))
                        put("supportedTypes", tvTypesArr)
                    }
                    catalog.put(entry)
                }
            }
            if (anyListOk) {
                repoStats[repoUrl.lowercase()] = repoCount to repoManifest.optString("name", "").trim()
            }
        }

        if (repoStats.isNotEmpty()) {
            synchronized(lock) {
                val currentRepos = readJsonArray(reposFile)
                var changed = false
                for (i in 0 until currentRepos.length()) {
                    val obj = currentRepos.optJSONObject(i) ?: continue
                    val stat = repoStats[obj.optString("url", "").trim().lowercase()] ?: continue
                    obj.put("extensionCount", stat.first)
                    obj.put("lastFetchedAt", nowMs)
                    obj.put("lastError", JSONObject.NULL)
                    if (stat.second.isNotBlank()) {
                        obj.put("name", stat.second)
                    }
                    changed = true
                }
                if (changed) writeJsonArray(reposFile, currentRepos)
            }
        }

        if (catalog.length() > 0) {
            synchronized(lock) { writeJsonArray(catalogCacheFile, catalog) }
            return catalog.toString()
        }
        if (repos.length() > 0) {
            return synchronized(lock) { readJsonArray(catalogCacheFile).toString() }
        }
        return catalog.toString()
    }

    fun listInstalled(): String {
        return synchronized(lock) { readJsonArray(installedFile).toString() }
    }

    private fun readPluginClassName(cs3File: File): String {
        ZipFile(cs3File).use { zip ->
            val entry = zip.getEntry("manifest.json")
                ?: throw IllegalStateException("Missing manifest.json in ${cs3File.name}")
            val text = zip.getInputStream(entry).bufferedReader().use { it.readText() }
            val json = JSONObject(text)
            return json.optString("pluginClassName", "").trim().ifBlank {
                throw IllegalStateException("Missing pluginClassName in ${cs3File.name}")
            }
        }
    }

    private fun loadPluginFile(internalName: String, cs3File: File): MainAPI? {
        synchronized(lock) {
            loadedApis[internalName]?.let { return it }
        }
        if (!cs3File.exists()) {
            throw IllegalStateException("Plugin file missing: ${cs3File.name}")
        }
        if (cs3File.canWrite()) {
            cs3File.setReadOnly()
        }

        val pluginClassName = readPluginClassName(cs3File)
        val absPath = cs3File.absolutePath

        // Remove any stale registrations for this file path before loading
        synchronized(lock) {
            APIHolder.allProviders.removeAll { it.sourcePlugin == absPath }
            extractorApis.removeAll { it.sourcePlugin == absPath }
        }

        val loader = PathClassLoader(absPath, appContext.classLoader)
        val cls = loader.loadClass(pluginClassName)
        val instance = cls.getDeclaredConstructor().newInstance()
        val plugin = instance as? BasePlugin
            ?: throw IllegalStateException("$pluginClassName does not extend BasePlugin")
        plugin.filename = absPath

        CloudStreamApp.initContext(appContext)
        PluginManager.currentlyLoading = internalName
        try {
            if (plugin is Plugin) {
                PluginManager.plugins[internalName] = plugin
                plugin.load(appContext)
            } else {
                plugin.load()
            }
        } finally {
            PluginManager.currentlyLoading = null
        }

        val api = APIHolder.allProviders.firstOrNull { it.sourcePlugin == absPath }
        synchronized(lock) {
            loadedPlugins[internalName] = plugin
            loadedFilePaths[internalName] = absPath
            if (api != null) {
                loadedApis[internalName] = api
            }
        }
        Log.i(TAG, "Loaded CS3 plugin $internalName (api=${api?.name ?: "extractor-only"})")
        return api
    }

    private fun unloadPlugin(internalName: String) {
        val plugin: BasePlugin?
        val absPath: String?
        synchronized(lock) {
            plugin = loadedPlugins.remove(internalName)
            loadedApis.remove(internalName)
            absPath = loadedFilePaths.remove(internalName)
            PluginManager.plugins.remove(internalName)
        }
        runCatching { plugin?.beforeUnload() }
        if (absPath != null) {
            APIHolder.allProviders.removeAll { it.sourcePlugin == absPath }
            extractorApis.removeAll { it.sourcePlugin == absPath }
        }
    }

    private fun findCatalogEntry(extensionId: String): JSONObject? {
        val arr = synchronized(lock) { readJsonArray(catalogCacheFile) }
        for (i in 0 until arr.length()) {
            val item = arr.optJSONObject(i) ?: continue
            if (item.optString("id") == extensionId) return item
        }
        return null
    }

    fun install(extensionId: String): String {
        val internalName = stripPrefix(extensionId)
        val fullId = "$ID_PREFIX$internalName"
        val entry = findCatalogEntry(fullId)
            ?: synchronized(lock) { installedMap()[fullId] }
            ?: throw IllegalStateException("Plugin $fullId not found in catalog. Refresh catalog first.")
        val dlUrl = entry.optString("sourceCodeUrl", "").trim()
        if (dlUrl.isEmpty()) {
            throw IllegalStateException("Missing download URL for $fullId")
        }

        unloadPlugin(internalName)
        val cs3File = cs3FileFor(internalName)
        downloadToFile(dlUrl, cs3File)

        // Instantiate immediately to surface incompatible .cs3 plugins on install
        try {
            loadPluginFile(internalName, cs3File)
        } catch (err: Throwable) {
            cs3File.setWritable(true)
            cs3File.delete()
            throw IllegalStateException(
                "Incompatible CS3 plugin $internalName: ${err.message ?: err.javaClass.simpleName}",
                err
            )
        }

        val installedEntry = JSONObject().apply {
            put("id", fullId)
            put("name", entry.optString("name", internalName))
            put("version", entry.optString("version", "1"))
            put("lang", entry.optString("lang", "en"))
            put("iconUrl", entry.optString("iconUrl", ""))
            put("sourceCodeUrl", dlUrl)
            put("baseUrl", entry.optString("baseUrl", ""))
            put("isNsfw", entry.optBoolean("isNsfw", false))
            put("hasCloudflare", false)
            put("repoUrl", entry.optString("repoUrl", ""))
            put("installedAt", System.currentTimeMillis())
            put("enabled", true)
            put("sha256", JSONObject.NULL)
            put("hasBackup", false)
            put("kind", "cloudstream")
            put("description", entry.optString("description", ""))
            put("supportedTypes", entry.optJSONArray("supportedTypes") ?: JSONArray())
        }

        synchronized(lock) {
            val existing = readJsonArray(installedFile)
            val updated = JSONArray()
            for (i in 0 until existing.length()) {
                val item = existing.optJSONObject(i) ?: continue
                if (item.optString("id") != fullId) updated.put(item)
            }
            updated.put(installedEntry)
            writeJsonArray(installedFile, updated)
        }
        return installedEntry.toString()
    }

    fun uninstall(extensionId: String): String {
        val internalName = stripPrefix(extensionId)
        val fullId = "$ID_PREFIX$internalName"
        unloadPlugin(internalName)
        val cs3File = cs3FileFor(internalName)
        if (cs3File.exists()) {
            cs3File.setWritable(true)
            cs3File.delete()
        }
        synchronized(lock) {
            val existing = readJsonArray(installedFile)
            val updated = JSONArray()
            for (i in 0 until existing.length()) {
                val item = existing.optJSONObject(i) ?: continue
                if (item.optString("id") != fullId) updated.put(item)
            }
            writeJsonArray(installedFile, updated)
        }
        return JSONObject().put("ok", true).toString()
    }

    fun toggleEnabled(extensionId: String, enabled: Boolean): String {
        val internalName = stripPrefix(extensionId)
        val fullId = "$ID_PREFIX$internalName"
        var target: JSONObject? = null
        synchronized(lock) {
            val arr = readJsonArray(installedFile)
            for (i in 0 until arr.length()) {
                val item = arr.optJSONObject(i) ?: continue
                if (item.optString("id") == fullId) {
                    item.put("enabled", enabled)
                    target = item
                }
            }
            if (target != null) writeJsonArray(installedFile, arr)
        }
        val entry = target ?: throw IllegalStateException("CS3 plugin $fullId is not installed")
        if (enabled) {
            loadPluginFile(internalName, cs3FileFor(internalName))
        } else {
            unloadPlugin(internalName)
        }
        return entry.toString()
    }

    private fun ensureApi(extensionId: String): MainAPI {
        val internalName = stripPrefix(extensionId)
        return loadPluginFile(internalName, cs3FileFor(internalName))
            ?: throw IllegalStateException("Plugin $internalName does not expose a MainAPI provider")
    }

    private fun searchItemJson(name: String, url: String, posterUrl: String?): JSONObject {
        return JSONObject().apply {
            put("name", name)
            put("url", url)
            put("posterUrl", posterUrl.orEmpty())
        }
    }

    private fun mapTvType(type: TvType?): String {
        return when (type) {
            TvType.TvSeries, TvType.AsianDrama, TvType.Cartoon -> "series"
            TvType.Anime, TvType.AnimeMovie, TvType.OVA -> "anime"
            TvType.Live -> "live"
            else -> "movie"
        }
    }

    suspend fun getHomeSections(extensionId: String): String {
        val api = ensureApi(extensionId)
        val sectionsMap = linkedMapOf<String, JSONArray>()
        val sectionSeenUrls = mutableMapOf<String, MutableSet<String>>()
        val mainPages = api.mainPage.take(4)

        for (mp in mainPages) {
            val resp = runCatching {
                withTimeout(15_000L) {
                    api.getMainPage(1, MainPageRequest(mp.name, mp.data, mp.horizontalImages))
                }
            }.getOrNull() ?: continue

            for (section in resp.items) {
                val secName = section.name.trim()
                    .ifBlank { mp.name.trim() }
                    .ifBlank { api.name }
                val bucket = sectionsMap.getOrPut(secName) { JSONArray() }
                val seen = sectionSeenUrls.getOrPut(secName) { mutableSetOf() }
                for (sr in section.list) {
                    if (sr.url.isBlank() || sr.name.isBlank() || !seen.add(sr.url)) continue
                    bucket.put(
                        JSONObject().apply {
                            put("name", sr.name)
                            put("url", sr.url)
                            put("posterUrl", sr.posterUrl.orEmpty())
                            put("mediaType", mapTvType(sr.type))
                        }
                    )
                }
            }
        }

        val out = JSONArray()
        for ((secName, items) in sectionsMap) {
            if (items.length() == 0) continue
            out.put(
                JSONObject()
                    .put("name", secName)
                    .put("items", items)
            )
        }
        return out.toString()
    }

    suspend fun latest(extensionId: String, page: Int): String {
        val api = ensureApi(extensionId)
        val items = JSONArray()
        val seenUrls = mutableSetOf<String>()
        var hasNext = false
        val mainPages = api.mainPage.take(MAX_MAIN_PAGES)
        for (mp in mainPages) {
            val resp = runCatching {
                withTimeout(MAIN_PAGE_TIMEOUT_MS) {
                    api.getMainPage(page.coerceAtLeast(1), MainPageRequest(mp.name, mp.data, mp.horizontalImages))
                }
            }.getOrNull() ?: continue
            if (resp.hasNext) hasNext = true
            for (section in resp.items) {
                for (sr in section.list) {
                    if (sr.url.isBlank() || !seenUrls.add(sr.url)) continue
                    items.put(searchItemJson(sr.name, sr.url, sr.posterUrl))
                }
            }
        }
        return JSONObject()
            .put("items", items)
            .put("hasNextPage", hasNext)
            .toString()
    }

    suspend fun search(extensionId: String, query: String, page: Int): String {
        val api = ensureApi(extensionId)
        val safePage = page.coerceAtLeast(1)
        val resultList = runCatching {
            withTimeout(MAIN_PAGE_TIMEOUT_MS) {
                api.search(query, safePage)
            }
        }.getOrNull()

        val items = JSONArray()
        var hasNext = false
        if (resultList != null) {
            hasNext = resultList.hasNext
            for (sr in resultList.items) {
                if (sr.url.isBlank()) continue
                items.put(searchItemJson(sr.name, sr.url, sr.posterUrl))
            }
        } else if (safePage == 1) {
            val fallback = runCatching {
                withTimeout(MAIN_PAGE_TIMEOUT_MS) { api.search(query) }
            }.getOrNull().orEmpty()
            for (sr in fallback) {
                if (sr.url.isBlank()) continue
                items.put(searchItemJson(sr.name, sr.url, sr.posterUrl))
            }
        }

        return JSONObject()
            .put("items", items)
            .put("hasNextPage", hasNext)
            .toString()
    }

    private fun mapShowStatus(status: ShowStatus?): Any {
        return when (status) {
            ShowStatus.Ongoing -> 0
            ShowStatus.Completed -> 1
            else -> JSONObject.NULL
        }
    }

    suspend fun getDetail(extensionId: String, url: String): String {
        val api = ensureApi(extensionId)
        val resp = withTimeout(MAIN_PAGE_TIMEOUT_MS) { api.load(url) }
            ?: throw IllegalStateException("No details returned by ${api.name}")

        val genres = JSONArray()
        resp.tags?.forEach { if (it.isNotBlank()) genres.put(it) }

        val episodes = JSONArray()
        var status: Any = JSONObject.NULL
        when (resp) {
            is MovieLoadResponse -> {
                if (resp.dataUrl.isNotBlank()) {
                    episodes.put(
                        JSONObject()
                            .put("name", "Movie")
                            .put("url", resp.dataUrl)
                    )
                }
            }
            is LiveStreamLoadResponse -> {
                if (resp.dataUrl.isNotBlank()) {
                    episodes.put(
                        JSONObject()
                            .put("name", "Live")
                            .put("url", resp.dataUrl)
                    )
                }
            }
            is TvSeriesLoadResponse -> {
                status = mapShowStatus(resp.showStatus)
                for ((idx, ep) in resp.episodes.withIndex()) {
                    val label = buildString {
                        if (ep.season != null && ep.episode != null) {
                            append("S%02dE%02d".format(ep.season, ep.episode))
                            if (!ep.name.isNullOrBlank()) append(" - ${ep.name}")
                        } else if (ep.episode != null) {
                            append("Episode ${ep.episode}")
                            if (!ep.name.isNullOrBlank()) append(" - ${ep.name}")
                        } else {
                            append(ep.name?.takeIf { it.isNotBlank() } ?: "Episode ${idx + 1}")
                        }
                    }
                    episodes.put(JSONObject().put("name", label).put("url", ep.data))
                }
            }
            is AnimeLoadResponse -> {
                status = mapShowStatus(resp.showStatus)
                val preferredList = resp.episodes[DubStatus.Subbed]
                    ?.takeIf { it.isNotEmpty() }
                    ?: resp.episodes[DubStatus.Dubbed]?.takeIf { it.isNotEmpty() }
                    ?: resp.episodes.values.firstOrNull().orEmpty()
                for ((idx, ep) in preferredList.withIndex()) {
                    val label = ep.name?.takeIf { it.isNotBlank() }
                        ?: "Episode ${ep.episode ?: (idx + 1)}"
                    episodes.put(JSONObject().put("name", label).put("url", ep.data))
                }
            }
        }

        return JSONObject().apply {
            put("name", resp.name)
            put("posterUrl", resp.posterUrl.orEmpty())
            put("description", resp.plot.orEmpty())
            put("genres", genres)
            put("status", status)
            put("url", resp.url.ifBlank { url })
            put("episodes", episodes)
        }.toString()
    }

    suspend fun getVideoList(extensionId: String, episodeUrl: String): String {
        val api = ensureApi(extensionId)
        val links = CopyOnWriteArrayList<ExtractorLink>()
        val subs = CopyOnWriteArrayList<SubtitleFile>()

        runCatching {
            withTimeout(LOAD_LINKS_TIMEOUT_MS) {
                api.loadLinks(
                    data = episodeUrl,
                    isCasting = false,
                    subtitleCallback = { sub ->
                        if (sub.url.startsWith("http://", true) || sub.url.startsWith("https://", true)) {
                            subs.add(sub)
                        }
                    },
                    callback = { link ->
                        if (link.url.startsWith("http://", true) || link.url.startsWith("https://", true)) {
                            links.add(link)
                        }
                    }
                )
            }
        }.onFailure { err ->
            Log.w(TAG, "loadLinks partial/error for ${api.name}: ${err.message}")
        }

        val subsJson = JSONArray()
        val seenSubUrls = mutableSetOf<String>()
        for (s in subs) {
            if (!seenSubUrls.add(s.url)) continue
            subsJson.put(
                JSONObject()
                    .put("url", s.url)
                    .put("label", s.lang.ifBlank { "Subtitle" })
                    .put("lang", s.lang.ifBlank { "en" })
            )
        }

        val sorted = links
            .distinctBy { it.url }
            .sortedByDescending { it.quality }

        val result = JSONArray()
        for (link in sorted) {
            val headers = JSONObject()
            link.headers.forEach { (k, v) ->
                if (k.isNotBlank() && v.isNotBlank()) headers.put(k, v)
            }
            if (link.referer.isNotBlank() && !headers.has("Referer") && !headers.has("referer")) {
                headers.put("Referer", link.referer)
            }
            val qualText = Qualities.getStringByInt(link.quality).takeIf {
                it.isNotBlank() && !it.equals("Unknown", ignoreCase = true)
            }
            val displayQuality = buildString {
                append(link.name.ifBlank { link.source.ifBlank { api.name } })
                if (qualText != null && !contains(qualText, ignoreCase = true)) {
                    append(" · ")
                    append(qualText)
                }
            }
            result.put(
                JSONObject()
                    .put("url", link.url)
                    .put("quality", displayQuality)
                    .put("headers", headers)
                    .put("subtitles", subsJson)
            )
        }
        return result.toString()
    }
}
