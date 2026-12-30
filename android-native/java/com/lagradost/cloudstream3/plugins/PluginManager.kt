package com.lagradost.cloudstream3.plugins

object PluginManager {
    @Suppress("ObjectPropertyName")
    @JvmField
    val `$stable`: Int = 8

    val plugins: LinkedHashMap<String, Plugin> = linkedMapOf()
    var currentlyLoading: String? = null
}
