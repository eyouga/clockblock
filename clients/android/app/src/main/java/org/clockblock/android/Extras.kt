// What this phone does on its own, without a rule: the counter over an app,
// a reminder after long use, and apps to open instead (ADR 0050).

package org.clockblock.android

import android.accessibilityservice.AccessibilityService
import android.content.Context
import android.content.SharedPreferences
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Gravity
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.TextView
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive

/** Settings of this phone; not part of the rules, so never synced. */
object Extras {
    const val COUNTER = "counter"
    const val NEAR_END = "near end"
    const val ALWAYS = "always"

    /** Minutes in one app before a reminder, 0 for none. */
    const val REMIND = "remind"
    private const val INSTEAD = "instead"

    fun prefs(context: Context): SharedPreferences = context.getSharedPreferences("extras", Context.MODE_PRIVATE)

    fun instead(context: Context): List<String> =
        prefs(context).getString(INSTEAD, null)?.let { parseJson(it).arr.mapNotNull { a -> a.str } } ?: emptyList()

    fun setInstead(context: Context, apps: List<String>) {
        prefs(context).edit().putString(INSTEAD, JsonArray(apps.map(::JsonPrimitive)).toString()).apply()
    }
}

/** What a budget has left: seconds, or videos (ADR 0047). */
private fun left(b: JsonElement): Long {
    val v = b["videos"]
    return if (v.isNull) (b["limit_secs"].long ?: 0) - (b["used_secs"].long ?: 0) else (v["limit"].long ?: 0) - (v["used"].long ?: 0)
}

/** How much of a budget is used, 1 for all of it. */
fun shareUsed(b: JsonElement): Double {
    val limit = maxOf(1, (if (b["videos"].isNull) b["limit_secs"] else b["videos"]["limit"]).long ?: 1)
    return (limit - left(b)).toDouble() / limit
}

/** "12 min left", "3 more videos". */
fun leftOf(b: JsonElement): String {
    val left = left(b)
    if (b["videos"].isNull) return if (left > 0) "${leftText(left)} left" else "Time is up"
    return when {
        left <= 0 -> "Last video"
        left == 1L -> "1 more video"
        else -> "$left more videos"
    }
}

/** What the counter says, of the budget closest to its end, and whether that changes every second. */
fun counter(status: JsonElement, always: Boolean): Pair<String, Boolean>? {
    val b = status["budgets"].arr.filter { it["counting"].bool == true }.maxByOrNull(::shareUsed) ?: return null
    if (!always && shareUsed(b) < 0.8) return null
    return leftOf(b) to (b["videos"].isNull && left(b) in 0..90)
}

/** A small text over the app in front; touches go through it. */
class CounterChip(private val service: AccessibilityService) {
    private val main = Handler(Looper.getMainLooper())
    private val windows = service.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private var view: TextView? = null
    @Volatile private var shown: String? = null

    fun show(text: String?) {
        if (text == shown) return
        shown = text
        main.post {
            try {
                put(text)
            } catch (e: Exception) {
                Log.w("clockblock", "counter failed", e)
                view = null
            }
        }
    }

    private fun barHeight(): Int {
        if (Build.VERSION.SDK_INT < 30) return (24 * service.resources.displayMetrics.density).toInt()
        val bars = WindowInsets.Type.statusBars() or WindowInsets.Type.displayCutout()
        return windows.maximumWindowMetrics.windowInsets.getInsetsIgnoringVisibility(bars).top
    }

    private fun put(text: String?) {
        val old = view
        if (text == null) {
            old?.let(windows::removeView)
            view = null
            return
        }
        if (old != null) {
            old.text = text
            return
        }
        val dp = service.resources.displayMetrics.density
        val chip = TextView(service).apply {
            this.text = text
            textSize = 13f
            setTextColor(0xFFFFFFFF.toInt())
            setPadding((10 * dp).toInt(), (3 * dp).toInt(), (10 * dp).toInt(), (3 * dp).toInt())
            background = GradientDrawable().apply {
                cornerRadius = 20 * dp
                setColor(0xB3000000.toInt())
            }
        }
        windows.addView(
            chip,
            WindowManager.LayoutParams(
                WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE,
                PixelFormat.TRANSLUCENT,
            ).apply {
                gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
                // Below the clock, and a camera in the middle of the screen.
                y = barHeight()
            },
        )
        view = chip
    }
}

/** Notices when one app has been in front for a while without a break. */
class LongUse {
    private var app: String? = null
    private var since = 0L
    private var told = 0L

    /** Minutes without a break, once for every `every` of them. */
    fun saw(now: Long, front: String?, every: Int): Long? {
        if (front != app) {
            app = front
            since = now
            told = 0
        }
        if (front == null || every <= 0) return null
        val times = (now - since) / (every * 60_000L)
        if (times <= told) return null
        told = times
        return times * every
    }
}
