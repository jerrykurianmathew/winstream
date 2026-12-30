package com.lagradost.cloudstream3.utils

import android.content.Context
import android.content.SharedPreferences
import com.lagradost.cloudstream3.utils.AppUtils.parseJson
import com.lagradost.cloudstream3.utils.AppUtils.toJson

object DataStore {
    @Suppress("ObjectPropertyName")
    @JvmField
    val `$stable`: Int = 8

    private const val PREFERENCES_NAME = "winstream_cs3_datastore"

    @Deprecated(
        "Use com.lagradost.cloudstream3.mapper directly",
        level = DeprecationLevel.WARNING,
        replaceWith = ReplaceWith("com.lagradost.cloudstream3.mapper"),
    )
    val mapper = com.lagradost.cloudstream3.mapper

    private fun getPreferences(context: Context): SharedPreferences {
        return context.getSharedPreferences(PREFERENCES_NAME, Context.MODE_PRIVATE)
    }

    fun Context.getSharedPrefs(): SharedPreferences {
        return getPreferences(this)
    }

    fun Context.getDefaultSharedPrefs(): SharedPreferences {
        return getSharedPreferences("${packageName}_preferences", Context.MODE_PRIVATE)
    }

    fun getFolderName(folder: String, path: String): String {
        return "$folder/$path"
    }

    fun Context.getKeys(folder: String): List<String> {
        val fixedFolder = folder.trimEnd('/') + "/"
        return this.getSharedPrefs().all.keys.filter { it.startsWith(fixedFolder) }
    }

    fun Context.containsKey(folder: String, path: String): Boolean {
        return containsKey(getFolderName(folder, path))
    }

    fun Context.containsKey(path: String): Boolean {
        return getSharedPrefs().contains(path)
    }

    fun Context.removeKey(folder: String, path: String) {
        removeKey(getFolderName(folder, path))
    }

    fun Context.removeKey(path: String) {
        try {
            val prefs = getSharedPrefs()
            if (prefs.contains(path)) {
                prefs.edit().remove(path).apply()
            }
        } catch (_: Exception) {
        }
    }

    fun Context.removeKeys(folder: String): Int {
        val keys = getKeys("$folder/")
        return try {
            val editor = getSharedPrefs().edit()
            keys.forEach { editor.remove(it) }
            editor.apply()
            keys.size
        } catch (_: Exception) {
            0
        }
    }

    fun <T> Context.setKey(path: String, value: T) {
        try {
            val encoded = value?.toJson()
            getSharedPrefs().edit().putString(path, encoded).apply()
        } catch (_: Exception) {
        }
    }

    fun <T> Context.setKey(folder: String, path: String, value: T) {
        setKey(getFolderName(folder, path), value)
    }

    @OptIn(com.lagradost.cloudstream3.InternalAPI::class)
    fun <T : Any> Context.getKey(path: String, valueType: Class<T>): T? {
        return try {
            val json = getSharedPrefs().getString(path, null) ?: return null
            parseJson(json, valueType.kotlin)
        } catch (_: Exception) {
            null
        }
    }

    inline fun <reified T : Any> Context.getKey(path: String, defVal: T? = null): T? {
        return try {
            val json = getSharedPrefs().getString(path, null) ?: return defVal
            parseJson<T>(json)
        } catch (_: Exception) {
            defVal
        }
    }

    inline fun <reified T : Any> Context.getKey(folder: String, path: String, defVal: T? = null): T? {
        return getKey(getFolderName(folder, path), defVal)
    }
}
