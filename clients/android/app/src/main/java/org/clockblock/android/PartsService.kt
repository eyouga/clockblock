// Tells which part of an app is in front, such as Shorts (ADR 0045). A
// service of its own, because this one may read the screen: it is off unless
// the user turns it on, hears only from apps whose parts a rule names, and
// asks only whether certain views are on screen and how large they are. Where
// a budget counts videos, it also hears how far their list was scrolled (ADR
// 0047). It decides nothing: ActivityService reports and enforces.

package org.clockblock.android

import android.accessibilityservice.AccessibilityService
import android.content.Context
import android.content.SharedPreferences
import android.graphics.Rect
import android.os.Build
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

    /** Apps whose videos a budget counts. */
    private var videoApps: Set<String> = emptySet()

    /**
     * The lists of videos seen, by which view on the screen they are: coming
     * back to one shows the same video, another one shows another.
     */
    private val lists = object : LinkedHashMap<Int, Videos>() {
        override fun removeEldestEntry(eldest: Map.Entry<Int, Videos>) = size > 20
    }
    private var list = 0
    private var opened = 0

    /** The list whose videos were told last, and the one about to be. */
    private var told = 0
    private var arriving = 0
    private val arrived = Runnable {
        arriving = 0
        if (list != 0 && Enforcement.app == Enforcement.part?.first) {
            told = list
            tellVideo()
        }
    }
    private var pageHeight = 0
    private val settle = Runnable { if (lists[list]?.pages?.settled(pageHeight) == true) tellVideo() }

    private class Videos(val number: Int) {
        val pages = Pages()
    }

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
        if (event.eventType == AccessibilityEvent.TYPE_VIEW_SCROLLED) return onScroll(event)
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

    /** Android tells how far a list was scrolled since version 9. */
    private fun onScroll(event: AccessibilityEvent) {
        if (Build.VERSION.SDK_INT < 28 || event.scrollDeltaY == 0) return
        val (app, section) = Enforcement.part ?: return
        if (event.packageName?.toString() != app) return
        val pager = Parts.pager(app, section) ?: return
        val node = event.source?.takeIf { it.viewIdResourceName == "$app:id/$pager" } ?: return
        val by = event.scrollDeltaY
        val height = Rect().also(node::getBoundsInScreen).height()
        worker.post {
            if (node.hashCode() != list) return@post
            pageHeight = height
            if (lists[list]?.pages?.scrolled(by, height) == true && list == told) tellVideo()
            worker.removeCallbacks(settle)
            worker.postDelayed(settle, SETTLED_MS)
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
        try {
            val state = host.call("state.get")
            videoApps = state["video_apps"].arr.mapNotNull { it.str }.toSet()
            wanted = Parts.wanted(state["app_sections"].arr.mapNotNull { it.str }, videoApps.toList())
        } catch (e: Exception) {
            Log.w(TAG, "state failed", e)
            return
        }
        // None would mean every app: this one's own events say nothing.
        val from = wanted.keys.ifEmpty { setOf(packageName) }.sorted().toTypedArray()
        // Scrolling only where videos are counted, and then every bit of it.
        val counts = videoApps.any { it in wanted }
        val types = AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED or AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED or
            if (counts) AccessibilityEvent.TYPE_VIEW_SCROLLED else 0
        val info = serviceInfo ?: return
        if (!from.contentEquals(info.packageNames) || info.eventTypes != types) {
            info.packageNames = from
            info.eventTypes = types
            info.notificationTimeout = if (counts) 0 else EVENTS_EVERY_MS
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
            ?: wanted[app]?.firstOrNull()?.takeIf { app in Enforcement.partsLost && kept.getBoolean(STRICT, false) }
        val now = section?.let { app to it }
        if (now == null || app !in videoApps || !showsList(root, "$app:id/${Parts.pager(app, now.second)}")) list = 0
        tell(now)
        // An app opened by a link shows what it had open before for a moment.
        if (list == told && Enforcement.video != null || list == arriving) return
        arriving = list
        worker.removeCallbacks(arrived)
        if (list != 0) worker.postDelayed(arrived, ARRIVES_MS)
    }

    /** Notes which list of videos is in front, if one is. */
    private fun showsList(root: AccessibilityNodeInfo, id: String): Boolean {
        val r = Rect()
        val node = root.findAccessibilityNodeInfosByViewId(id).filter { it.isVisibleToUser }.maxByOrNull {
            it.getBoundsInScreen(r)
            r.width() * r.height()
        } ?: return false
        // Which view it is, in which window: not what it shows.
        list = node.hashCode()
        lists.getOrPut(list) { Videos(opened++) }
        return true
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
        Enforcement.video = null
        Enforcement.service?.partChanged()
    }

    private fun tellVideo() {
        val video = video()
        if (Enforcement.video == video) return
        Enforcement.video = video
        Enforcement.service?.partChanged()
    }

    /** Which video it is, only as numbers of ours: the same again after going back. */
    private fun video(): String? =
        lists[list]?.let { "$started-${it.number}-${it.pages.at}" }

    private val started = System.currentTimeMillis().toString(36)

    companion object {
        private const val TAG = "clockblock"
        private const val AT_MOST_EVERY_MS = 300L
        private const val EVENTS_EVERY_MS = 200L
        private const val SETTLED_MS = 500L
        private const val ARRIVES_MS = 1_000L
        private const val EVERY_MS = 2_000L
        private const val LOST_AFTER = 30

        /** Treat an app whose parts got lost as if it were the part. */
        const val STRICT = "strict"

        fun prefs(context: Context): SharedPreferences = context.getSharedPreferences("parts", Context.MODE_PRIVATE)
    }
}
