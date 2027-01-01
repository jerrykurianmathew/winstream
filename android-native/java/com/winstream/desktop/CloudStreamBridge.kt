package com.winstream.desktop

import android.webkit.JavascriptInterface
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.json.JSONObject

class CloudStreamBridge(
    private val activity: MainActivity,
    private val host: CloudStreamHost,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    fun destroy() {
        scope.cancel()
    }

    @JavascriptInterface
    fun isAvailable(): Boolean = true

    @JavascriptInterface
    fun invoke(callId: String, method: String, argsJson: String) {
        scope.launch {
            try {
                val args = if (argsJson.isBlank()) JSONObject() else JSONObject(argsJson)
                val result = when (method) {
                    "tryAddRepo" -> host.tryAddRepo(args.optString("url", ""))
                    "testRepo" -> host.testRepo(args.optString("url", ""))
                    "listRepos" -> host.listRepos()
                    "toggleRepo" -> host.toggleRepo(
                        args.optString("url", ""),
                        args.optBoolean("enabled", true),
                    )
                    "removeRepo" -> host.removeRepo(args.optString("url", ""))
                    "fetchCatalog" -> host.fetchCatalog()
                    "listInstalled" -> host.listInstalled()
                    "install" -> host.install(args.optString("extensionId", ""))
                    "uninstall" -> host.uninstall(args.optString("extensionId", ""))
                    "toggleEnabled" -> host.toggleEnabled(
                        args.optString("extensionId", ""),
                        args.optBoolean("enabled", true),
                    )
                    "latest" -> host.latest(
                        args.optString("extensionId", ""),
                        args.optInt("page", 1),
                    )
                    "getHomeSections" -> host.getHomeSections(
                        args.optString("extensionId", ""),
                    )
                    "search" -> host.search(
                        args.optString("extensionId", ""),
                        args.optString("query", ""),
                        args.optInt("page", 1),
                    )
                    "getDetail" -> host.getDetail(
                        args.optString("extensionId", ""),
                        args.optString("url", ""),
                    )
                    "getVideoList" -> {
                        val reqMaxWait = args.optLong("maxWaitMs", 0L)
                        val reqIdleCutoff = args.optLong("idleCutoffMs", 0L)
                        if (reqMaxWait > 0L || reqIdleCutoff > 0L) {
                            host.getVideoList(
                                extensionId = args.optString("extensionId", ""),
                                episodeUrl = args.optString("episodeUrl", ""),
                                maxWaitMs = if (reqMaxWait > 0L) reqMaxWait else 18_000L,
                                idleCutoffMs = if (reqIdleCutoff > 0L) reqIdleCutoff else 5_500L,
                                onProgress = { partial ->
                                    activity.dispatchCloudStreamProgress(callId, partial)
                                },
                            )
                        } else {
                            host.getVideoList(
                                extensionId = args.optString("extensionId", ""),
                                episodeUrl = args.optString("episodeUrl", ""),
                                onProgress = { partial ->
                                    activity.dispatchCloudStreamProgress(callId, partial)
                                },
                            )
                        }
                    }
                    "setDnsMode" -> host.setDnsMode(
                        args.optString("dnsMode", "system"),
                    )
                    "setDomainOverrides" -> host.setDomainOverrides(
                        args.optString("domainsJson", "{}"),
                    )
                    "exportBackup" -> host.exportBackup()
                    "importBackup" -> host.importBackup(
                        args.optString("backupJson", "{}"),
                    )
                    else -> throw IllegalArgumentException("Unknown CS3 bridge method: $method")
                }
                activity.dispatchCloudStreamResult(callId, ok = true, payload = result)
            } catch (err: Throwable) {
                val message = err.message?.takeIf { it.isNotBlank() } ?: err.javaClass.simpleName
                activity.dispatchCloudStreamResult(callId, ok = false, payload = message)
            }
        }
    }
}
