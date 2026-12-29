// Tells which part of an app is in front, such as Shorts (ADR 0045). A
// service of its own, because this one may read the screen: it is off unless
// the user turns it on, hears only from apps whose parts a rule names, and
// asks only whether certain views are on screen and how large they are. It
// decides nothing: ActivityService reports and enforces.

package org.clockblock.android

import android.accessibilityservice.AccessibilityService
import android.content.Context
import android.content.SharedPreferences
import android.graphics.Rect
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo

class PartsService : AccessibilityService() {
    private lateinit var host: CoreHost
    private lateinit var thread: HandlerThread
    private lateinit var worker: Handler
    private lateinit var kept: SharedPreferences

    // Touched on the worker thread only.
    private var wanted: Map<String, Set<String>> = emptyMap()
    private var lastLook = 0L
    private var due = false
    private val unfamiliar = mutableMapOf<String, Int>()

    private val onCore: (CoreEvent) -> Unit = { e ->
        if (e.method == "state.changed") worker.post(::learnWanted)
    }

    /** For what comes without an event, and to notice a changed app. */
    private val loop = object : Runnable {
        override fun run() {
            if (Enforcement.app in wanted) look(counts = true)
            worker.postDelayed(this, EVERY_MS)
        }
    }

    override fun onServiceConnected() {
        host = ClockblockApp.of(this).host
        kept = prefs(this)
        thread = HandlerThread("clockblock-parts").apply { start() }
        worker = Handler(thread.looper)
        host.listen(onCore)
        worker.post(::learnWanted)
        worker.post(loop)
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent) {
        worker.post {
            if (due) return@post
            due = true
            val wait = (lastLook + AT_MOST_EVERY_MS - SystemClock.elapsedRealtime()).coerceAtLeast(0)
            worker.postDelayed({
                due = false
                look()
            }, wait)
        }
    }

    override fun onInterrupt() {}

    override fun onDestroy() {
        if (::worker.isInitialized) {
            host.unlisten(onCore)
            thread.quitSafely()
            tell(null)
        }
        super.onDestroy()
    }

    /** Listens to the apps the rules name a part of, and to no other. */
    private fun learnWanted() {
        wanted = try {
            Parts.wanted(host.call("state.get")["app_sections"].arr.mapNotNull { it.str })
        } catch (e: Exception) {
            Log.w(TAG, "state failed", e)
            return
        }
        // None would mean every app: this one's own events say nothing.
        val from = wanted.keys.ifEmpty { setOf(packageName) }.sorted().toTypedArray()
        val info = serviceInfo ?: return
        if (!from.contentEquals(info.packageNames)) {
            info.packageNames = from
            serviceInfo = info
        }
        if (Enforcement.part?.first !in wanted) tell(null)
    }

    private fun look(counts: Boolean = false) {
        lastLook = SystemClock.elapsedRealtime()
        val root = rootInActiveWindow ?: return
        val app = root.packageName?.toString() ?: return
        val known = Parts.apps[app]?.takeIf { app in wanted } ?: return
        val window = Rect().also(root::getBoundsInScreen)
        val shareOf = { view: String -> share(root, window, "$app:id/$view") }
        val part = known.recognise(shareOf)
        if (counts) watchVersion(app, part != null || known.familiar(shareOf))
        val section = part?.section
            ?: wanted[app]?.first()?.takeIf { app in Enforcement.partsLost && kept.getBoolean(STRICT, false) }
        tell(section?.let { app to it })
    }

    private fun share(root: AccessibilityNodeInfo, window: Rect, id: String): Float {
        val area = window.width().toFloat() * window.height()
        if (area <= 0) return 0f
        val r = Rect()
        return root.findAccessibilityNodeInfosByViewId(id).filter { it.isVisibleToUser }.maxOfOrNull {
            it.getBoundsInScreen(r)
            if (r.intersect(window)) r.width() * r.height() / area else 0f
        } ?: 0f
    }

    /**
     * "Not in Shorts" and "Shorts not recognised any more" look the same. A
     * new version of an app in which nothing known shows up in a minute of
     * use is one whose views were renamed.
     */
    private fun watchVersion(app: String, familiar: Boolean) {
        val version = try {
            packageManager.getPackageInfo(app, 0).longVersionCode
        } catch (_: Exception) {
            return
        }
        if (familiar) {
            unfamiliar.remove(app)
            Enforcement.partsLost -= app
            if (kept.getLong(app, 0) != version) kept.edit().putLong(app, version).apply()
        } else if (kept.getLong(app, 0) != version && app !in Enforcement.partsLost) {
            val n = (unfamiliar[app] ?: 0) + 1
            unfamiliar[app] = n
            if (n < LOST_AFTER) return
            Enforcement.partsLost += app
            val name = AppCatalog.name(app)
            ClockblockApp.post(
                this, "$name has changed",
                "Clockblock no longer recognises its parts after an update. Rules on $name as a whole still work.",
                "parts-$app".hashCode(),
            )
        }
    }

    private fun tell(part: Pair<String, String>?) {
        if (Enforcement.part == part) return
        Enforcement.part = part
        Enforcement.service?.partChanged()
    }

    companion object {
        private const val TAG = "clockblock"
        private const val AT_MOST_EVERY_MS = 300L
        private const val EVERY_MS = 2_000L
        private const val LOST_AFTER = 30

        /** Treat an app whose parts got lost as if it were the part. */
        const val STRICT = "strict"

        fun prefs(context: Context): SharedPreferences = context.getSharedPreferences("parts", Context.MODE_PRIVATE)
    }
}
