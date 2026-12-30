package com.lagradost.cloudstream3.plugins

object PluginManager {
    val plugins: LinkedHashMap<String, Plugin> = linkedMapOf()
    var currentlyLoading: String? = null
}
