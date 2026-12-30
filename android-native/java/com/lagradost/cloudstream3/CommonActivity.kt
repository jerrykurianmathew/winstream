package com.lagradost.cloudstream3

import android.app.Activity
import android.content.res.Resources
import android.os.Handler
import android.os.Looper
import android.util.DisplayMetrics
import android.widget.Toast
import androidx.annotation.MainThread
import androidx.annotation.StringRes
import java.lang.ref.WeakReference
import kotlin.math.max
import kotlin.math.min

object CommonActivity {
    @Suppress("ObjectPropertyName")
    @JvmField
    val `$stable`: Int = 8

    private var _activity: WeakReference<Activity>? = null
    var activity: Activity?
        get() = _activity?.get()
        private set(value) {
            _activity = WeakReference(value)
        }

    @MainThread
    fun setActivityInstance(newActivity: Activity?) {
        activity = newActivity
    }

    val displayMetrics: DisplayMetrics
        get() = Resources.getSystem().displayMetrics

    val screenWidth: Int
        get() = max(displayMetrics.widthPixels, displayMetrics.heightPixels)

    val screenHeight: Int
        get() = min(displayMetrics.widthPixels, displayMetrics.heightPixels)

    fun showToast(message: String?, duration: Int? = null) {
        val text = message?.trim().orEmpty()
        if (text.isEmpty()) return
        val ctx = activity ?: CloudStreamApp.context ?: return
        Handler(Looper.getMainLooper()).post {
            try {
                Toast.makeText(ctx, text, duration ?: Toast.LENGTH_SHORT).show()
            } catch (_: Exception) {
            }
        }
    }

    fun showToast(@StringRes message: Int, duration: Int? = null) {
        val ctx = activity ?: CloudStreamApp.context ?: return
        try {
            showToast(ctx.getString(message), duration)
        } catch (_: Exception) {
        }
    }
}
