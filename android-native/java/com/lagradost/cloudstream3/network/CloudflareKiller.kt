package com.lagradost.cloudstream3.network

import android.util.Log
import android.webkit.CookieManager
import androidx.annotation.AnyThread
import com.lagradost.cloudstream3.mvvm.safe
import com.lagradost.nicehttp.getHeaders
import kotlinx.coroutines.runBlocking
import okhttp3.Headers
import okhttp3.Interceptor
import okhttp3.Request
import okhttp3.Response
import java.net.URI
import java.util.concurrent.ConcurrentHashMap

@AnyThread
class CloudflareKiller : Interceptor {
    companion object {
        @Suppress("ObjectPropertyName")
        @JvmField
        val `$stable`: Int = 8

        const val TAG = "CloudflareKiller"
        private val ERROR_CODES = listOf(403, 503)
        private val CLOUDFLARE_SERVERS = listOf("cloudflare-nginx", "cloudflare")
        private const val FAILED_HOST_COOLDOWN_MS = 180_000L

        fun parseCookieMap(cookie: String): Map<String, String> {
            return cookie.split(";")
                .associate { entry ->
                    val idx = entry.indexOf('=')
                    if (idx > 0) {
                        entry.substring(0, idx).trim() to entry.substring(idx + 1).trim()
                    } else {
                        "" to ""
                    }
                }
                .filter { it.key.isNotBlank() && it.value.isNotBlank() }
        }
    }

    val savedCookies: MutableMap<String, Map<String, String>> = ConcurrentHashMap()
    private val failedHosts: ConcurrentHashMap<String, Long> = ConcurrentHashMap()

    fun getCookieHeaders(url: String): Headers {
        val host = safe { URI(url).host }
        val userAgentHeaders = WebViewResolver.webViewUserAgent?.let {
            mapOf("user-agent" to it)
        } ?: emptyMap()
        val cookies = if (host != null) savedCookies[host] ?: emptyMap() else emptyMap()
        return getHeaders(userAgentHeaders, null, cookies)
    }

    private fun proceedWithCookies(
        chain: Interceptor.Chain,
        request: Request,
        cookies: Map<String, String>,
    ): Response {
        val userAgentHeaders = WebViewResolver.webViewUserAgent?.let {
            mapOf("user-agent" to it)
        } ?: emptyMap()
        val existingHeaders = request.headers.toMap()
        val merged = getHeaders(existingHeaders + userAgentHeaders, null, cookies)
        val newRequest = request.newBuilder().headers(merged).build()
        return chain.proceed(newRequest)
    }

    private fun getWebViewCookie(url: String): String? {
        return safe { CookieManager.getInstance().getCookie(url) }
    }

    private suspend fun bypassCloudflare(chain: Interceptor.Chain, request: Request): Response? {
        val url = request.url.toString()
        val host = request.url.host

        // Reuse existing WebView cf_clearance cookie if present
        val existingCookie = getWebViewCookie(url)?.let { parseCookieMap(it) }.orEmpty()
        if (existingCookie.containsKey("cf_clearance")) {
            savedCookies[host] = existingCookie
            return proceedWithCookies(chain, request, existingCookie)
        }

        // Solve challenge via library-android's headless WebViewResolver
        val resolver = WebViewResolver(
            interceptUrl = Regex("^$"),
            userAgent = WebViewResolver.webViewUserAgent,
            useOkhttp = false,
            timeout = 10_000L,
        )
        try {
            resolver.resolveUsingWebView(
                url = url,
                requestCallBack = { req ->
                    val solved = getWebViewCookie(req.url.toString())
                        ?.let { parseCookieMap(it) }
                        .orEmpty()
                    solved.containsKey("cf_clearance")
                }
            )
        } catch (_: Throwable) {
        }

        val resolvedCookie = getWebViewCookie(url)?.let { parseCookieMap(it) }.orEmpty()
        if (resolvedCookie.containsKey("cf_clearance")) {
            savedCookies[host] = resolvedCookie
            failedHosts.remove(host)
            Log.d(TAG, "Captured Cloudflare cookie for $host")
            return proceedWithCookies(chain, request, resolvedCookie)
        }
        failedHosts[host] = System.currentTimeMillis()
        return null
    }

    override fun intercept(chain: Interceptor.Chain): Response = runBlocking {
        val request = chain.request()
        val host = request.url.host
        val cached = savedCookies[host]
        if (cached != null) {
            return@runBlocking proceedWithCookies(chain, request, cached)
        }

        val response = chain.proceed(request)
        val server = response.header("Server")?.lowercase().orEmpty()
        val isCfChallenge = server in CLOUDFLARE_SERVERS && response.code in ERROR_CODES
        if (!isCfChallenge) {
            return@runBlocking response
        }

        val failedAt = failedHosts[host]
        if (failedAt != null && (System.currentTimeMillis() - failedAt) < FAILED_HOST_COOLDOWN_MS) {
            return@runBlocking response
        }

        response.close()
        val retried = try {
            bypassCloudflare(chain, request)
        } catch (_: Throwable) {
            failedHosts[host] = System.currentTimeMillis()
            null
        }
        if (retried != null) {
            return@runBlocking retried
        }
        chain.proceed(request)
    }
}
