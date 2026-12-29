// Tells which part of an app is in front, such as Shorts (ADR 0045). A
// service of its own, because this one may read the screen: it is off unless
// the user turns it on, hears only from apps whose parts a rule names, and
// asks only whether certain views are on screen and how large they are. Where
// a budget counts videos, it also hears how far their list was scrolled (ADR
// 0047). It decides nothing: ActivityService reports and enforces. Only what
// is blocked and shares its screen with the rest of an app is covered here,
// where its place on the screen is known (ADR 0049).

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

    /** Lists recognised by what was beside them, by app and section. */
    private val known = mutableMapOf<String, MutableMap<String, Int>>()
    private val tabLearner = TabLearner()

    /** Parts that are blocked or ask for a pause now. */
    private var shut: Map<String, Level> = emptyMap()
    private lateinit var covers: Covers
    private val again = Runnable { look() }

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
        if (e.method == "state.changed") worker.post {
            learnWanted()
            if (Enforcement.app in wanted) look()
        }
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
        covers = Covers(this) { target ->
            Enforcement.service?.explain(target, if (shut[target] is Level.Friction) BlockActivity.PAUSE else BlockActivity.BLOCK)
        }
        Enforcement.parts = this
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

    /** Another app came in front, or something of the system over it. */
    fun frontChanged() {
        if (!covers.any && shut.isEmpty()) return
        // Off at once: covers lie over everything, also the next app.
        if (Enforcement.app !in wanted) covers.show(emptyList()) else worker.post(again)
    }

    override fun onDestroy() {
        Enforcement.parts = null
        if (::worker.isInitialized) {
            covers.show(emptyList())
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
            val sections = state["app_sections"].arr.mapNotNull { it.str }
            wanted = Parts.wanted(sections, videoApps.toList())
            shut = sections.filter { Parts.part(it) != null }.associateWith {
                val r = host.call("state.level", jobj("target" to jobj("kind" to "app", "platform_id" to it)))
                if (r["bypassed"].bool == true) Level.Allow else levelOf(r["level"])
            }.filterValues { it == Level.Block || it is Level.Friction }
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
        val parts = Parts.apps[app]?.takeIf { app in wanted && app == Enforcement.app }
        if (parts == null) {
            // A finger on a cover makes that the active window.
            if (app == packageName && Enforcement.app != app) return
            // Something lies over the app, such as the notifications: no
            // event tells when it is gone.
            covers.show(emptyList())
            if (shut.isNotEmpty() && Enforcement.app in wanted) again(AGAIN_MS)
            return
        }
        val screen = Seen(root, app, parts.tabs)
        val part = parts.recognise(screen, wanted[app].orEmpty(), known.getOrPut(app, ::mutableMapOf))
        if (counts) watchVersion(app, part != null || parts.familiar(screen))
        learnTab(app, part, screen)
        cover(app, parts, part, screen)
        // What is covered isn't used.
        if (part?.covers == true && "$app/${part.section}" in shut) {
            list = 0
            return tell(null)
        }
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

    private fun again(ms: Long) {
        worker.removeCallbacks(again)
        worker.postDelayed(again, ms)
    }

    /** The window in front, by the names of its views: never what they show. */
    private class Seen(private val root: AccessibilityNodeInfo, private val app: String, bar: String?) : Screen {
        private val window = boxOf(root)

        /** The largest view of that name on screen. */
        private fun largest(view: String): Pair<AccessibilityNodeInfo, Box>? =
            root.findAccessibilityNodeInfosByViewId("$app:id/$view").filter { it.isVisibleToUser }
                .map { it to boxOf(it) }.maxByOrNull { it.second.area }

        fun box(view: String): Box? = largest(view)?.second?.let {
            Box(maxOf(it.left, window.left), maxOf(it.top, window.top), minOf(it.right, window.right), minOf(it.bottom, window.bottom))
        }?.takeIf { it.area > 0 }

        override fun share(view: String): Float = (box(view)?.area ?: 0) / window.area.coerceAtLeast(1).toFloat()

        override fun which(view: String): Int = largest(view)?.first?.hashCode() ?: 0

        /** The app's tabs, from the left. */
        val tabs: List<AccessibilityNodeInfo> by lazy {
            var n = bar?.let(::largest)?.first
            while (n != null && n.childCount == 1) n = n.getChild(0)
            n?.let { row -> (0 until row.childCount).mapNotNull(row::getChild) } ?: emptyList()
        }
        override val tab: Int? get() = tabs.indexOfFirst { it.isSelected }.takeIf { it >= 0 }
    }

    /** Remembers which tab opens a part, to hide it while that is blocked. */
    private fun learnTab(app: String, part: Part?, screen: Seen) {
        val opens = part?.takeIf { !it.covers }
        val tab = tabLearner.saw(SystemClock.elapsedRealtime(), screen.tab, opens != null) ?: return
        val key = "tab $app/${opens?.section}"
        // Another number of tabs is another bar.
        val seen = "$tab of ${screen.tabs.size}"
        if (kept.getString(key, null) != seen) kept.edit().putString(key, seen).apply()
    }

    /** Covers what is blocked in the app in front, and the tabs that lead there. */
    private fun cover(app: String, parts: AppParts, part: Part?, screen: Seen) {
        val now = mutableListOf<Cover>()
        val target = "$app/${part?.section}"
        shut[target]?.takeIf { part?.covers == true }?.let { level ->
            val whole = part?.views?.firstNotNullOfOrNull(screen::box) ?: return@let
            val left = parts.over.mapNotNull(screen::box).fold(listOf(whole)) { boxes, hole -> boxes.flatMap { it - hole } }
            val largest = left.maxByOrNull { it.area }
            val text = if (level == Level.Block) "${part?.label} is blocked now.\nTap to see why." else "${part?.label} is paused.\nTap to open it."
            left.mapTo(now) { Cover(it, target, if (it == largest) text else "") }
        }
        if (kept.getBoolean(HIDE_TABS, true)) for (p in parts.parts) {
            val to = "$app/${p.section}"
            if (p.covers || shut[to] != Level.Block) continue
            val seen = kept.getString("tab $to", null)?.split(" of ")?.mapNotNull { it.toIntOrNull() } ?: continue
            if (seen.size != 2 || seen[1] != screen.tabs.size) continue
            // In front already: it is about to be left.
            if (part != p) screen.tabs.getOrNull(seen[0])?.let { now += Cover(boxOf(it), to, "") }
        }
        covers.show(now)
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
        private const val AGAIN_MS = 500L

        private fun boxOf(node: AccessibilityNodeInfo): Box =
            Rect().also(node::getBoundsInScreen).let { Box(it.left, it.top, it.right, it.bottom) }

        /** Cover the tab that leads to a blocked part. */
        const val HIDE_TABS = "hide tabs"

        /** Treat an app whose parts got lost as if it were the part. */
        const val STRICT = "strict"

        fun prefs(context: Context): SharedPreferences = context.getSharedPreferences("parts", Context.MODE_PRIVATE)
    }
}
