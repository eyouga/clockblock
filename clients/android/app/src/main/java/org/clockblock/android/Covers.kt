// Plain covers over parts of another app that are blocked while the rest of
// it stays usable, such as a feed (ADR 0049). Drawn by the accessibility
// service, so no permission to draw over other apps is needed.

package org.clockblock.android

import android.accessibilityservice.AccessibilityService
import android.content.Context
import android.content.res.Configuration
import android.graphics.PixelFormat
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Gravity
import android.view.WindowManager
import android.widget.TextView

/** `text` is empty on what is too small for one. A tap says more about `target`. */
data class Cover(val box: Box, val target: String, val text: String)

class Covers(private val service: AccessibilityService, private val tapped: (String) -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    private val windows = service.getSystemService(Context.WINDOW_SERVICE) as WindowManager

    // Touched on the main thread only.
    private val up = mutableListOf<Pair<Cover, TextView>>()

    /** What was asked for last, to do nothing when nothing changed. */
    @Volatile private var asked: List<Cover> = emptyList()

    val any: Boolean get() = asked.isNotEmpty()

    fun show(covers: List<Cover>) {
        if (covers == asked) return
        asked = covers
        main.post {
            try {
                put(covers)
            } catch (e: Exception) {
                // The service is going away, and its windows with it.
                Log.w("clockblock", "cover failed", e)
                up.clear()
            }
        }
    }

    private fun put(covers: List<Cover>) {
        while (up.size > covers.size) windows.removeView(up.removeAt(up.size - 1).second)
        covers.forEachIndexed { i, c ->
            val old = up.getOrNull(i)
            if (old?.first == c) return@forEachIndexed
            val view = old?.second ?: TextView(service)
            dress(view, c)
            if (old == null) {
                windows.addView(view, place(c.box))
                up.add(c to view)
            } else {
                windows.updateViewLayout(view, place(c.box))
                up[i] = c to view
            }
        }
    }

    private fun dress(view: TextView, c: Cover) {
        val dark = service.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        val pad = (24 * service.resources.displayMetrics.density).toInt()
        view.setBackgroundColor(if (dark) 0xFF0F0F0F.toInt() else 0xFFFFFFFF.toInt())
        view.setTextColor(if (dark) 0xFFAAAAAA.toInt() else 0xFF606060.toInt())
        view.gravity = Gravity.CENTER
        // With a keyboard, Android tints what has the focus.
        view.defaultFocusHighlightEnabled = false
        view.textSize = 16f
        view.text = c.text
        if (c.text.isEmpty()) view.setPadding(0, 0, 0, 0) else view.setPadding(pad, pad, pad, pad)
        view.contentDescription = c.text.ifEmpty { "${AppCatalog.name(c.target)} is blocked now" }
        view.setOnClickListener { tapped(c.target) }
    }

    /** At its place on the screen, over everything, without taking the keyboard from the app. */
    private fun place(b: Box) = WindowManager.LayoutParams(
        b.width, b.height, b.left, b.top,
        WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
            WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
        PixelFormat.OPAQUE,
    ).apply {
        gravity = Gravity.TOP or Gravity.LEFT
        windowAnimations = 0
        if (Build.VERSION.SDK_INT >= 28) layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        if (Build.VERSION.SDK_INT >= 30) fitInsetsTypes = 0
    }
}
