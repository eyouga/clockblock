// Activity source and enforcer (ADR 0031, 0033): learns the foreground app
// from window state changes (never window content), reports it to the core,
// and applies the core's decision. While enabled, the system keeps it bound,
// so it also hosts the core's one-second tick.

package org.clockblock.android

import android.accessibilityservice.AccessibilityService
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.media.AudioManager
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import android.view.KeyEvent
import android.view.accessibility.AccessibilityEvent
import android.view.inputmethod.InputMethodManager
import android.widget.Toast
import kotlinx.serialization.json.JsonElement

/** State shared by the service and the block screen. */
object Enforcement {
    @Volatile var service: ActivityService? = null
    @Volatile var parts: PartsService? = null

    /** The app, or part of one, the block screen is in front of, while it is. */
    @Volatile var covering: String? = null

    /** The app in front, as [ActivityService] knows it. */
    @Volatile var app: String? = null

    /** The app and section in front, as [PartsService] last saw them (ADR 0045). */
    @Volatile var part: Pair<String, String>? = null

    /** Which video that part shows, as a text of [PartsService]'s own (ADR 0047). */
    @Volatile var video: String? = null

    /** Apps whose parts are no longer recognised after an update. */
    @Volatile var partsLost: Set<String> = emptySet()

    fun enabled(context: Context, service: Class<*> = ActivityService::class.java): Boolean {
        val me = ComponentName(context, service)
        val s = Settings.Secure.getString(context.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES)
            ?: return false
        return s.split(':').any { ComponentName.unflattenFromString(it) == me }
    }
}

class ActivityService : AccessibilityService() {
    private lateinit var host: CoreHost
    private val main = Handler(Looper.getMainLooper())
    private lateinit var thread: HandlerThread
    private lateinit var worker: Handler

    /** Foreground app (package); touched on the worker thread only. */
    private var foreground: String? = null
        set(app) {
            field = app
            Enforcement.app = app
        }

    /** Which apps can move a video to a floating window. */
    private val floats = mutableMapOf<String, Boolean>()

    /** The blocked part of an app that was just left with Back, and when. */
    private var left: Pair<String, Long>? = null
    private var lastReport = 0L
    private var lastFlush = 0L
    private val warned = mutableSetOf<String>()
    private var shown: Pair<String, Long>? = null
    private var ignored: Set<String> = emptySet()

    private lateinit var chip: CounterChip
    private var counterDue = 0L
    private var widgetDue = 0L
    private val longUse = LongUse()

    private val onCore: (CoreEvent) -> Unit = { e ->
        if (e.method == "state.changed") worker.post { enforce() }
    }

    private val screen = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            worker.post {
                report()
                if (intent.action == Intent.ACTION_SCREEN_OFF) flush()
            }
        }
    }

    private val loop = object : Runnable {
        override fun run() {
            try {
                host.tick()
            } catch (e: Exception) {
                Log.w(TAG, "tick failed", e)
            }
            val now = SystemClock.elapsedRealtime()
            // Also a safety net: an app that opens a second window right
            // away (a splash, a first-run screen) can land over the block
            // screen after the event that triggered it.
            enforce()
            if (now - lastReport >= REPORT_EVERY_MS) report()
            if (now - lastFlush >= FLUSH_EVERY_MS) flush()
            try {
                extras(now)
            } catch (e: Exception) {
                Log.w(TAG, "extras failed", e)
            }
            worker.postDelayed(this, 1000)
        }
    }

    override fun onServiceConnected() {
        host = ClockblockApp.of(this).host
        val imes = getSystemService(InputMethodManager::class.java)?.inputMethodList?.map { it.packageName } ?: emptyList()
        // Overlays that don't replace the app in front.
        ignored = setOf("com.android.systemui", "android") + imes
        thread = HandlerThread("clockblock-core").apply { start() }
        worker = Handler(thread.looper)
        chip = CounterChip(this)
        host.listen(onCore)
        registerReceiver(
            screen,
            IntentFilter().apply {
                addAction(Intent.ACTION_SCREEN_OFF)
                addAction(Intent.ACTION_SCREEN_ON)
                addAction(Intent.ACTION_USER_PRESENT)
            },
        )
        Enforcement.service = this
        worker.post(loop)
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent) {
        if (event.eventType != AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED) return
        val pkg = event.packageName?.toString() ?: return
        if (pkg in ignored) {
            Enforcement.parts?.frontChanged()
            // It would lie over the notifications.
            chip.show(null)
            return
        }
        // A cover over a part of an app is a window of ours, and not in front.
        if (pkg == packageName && event.className?.startsWith(pkg) != true) return
        // Part of a window came or went. YouTube says so after it was left,
        // which doesn't bring it back in front.
        val pane = event.contentChangeTypes != 0
        worker.post {
            if (pane && pkg != foreground) return@post
            if (pkg != foreground) {
                foreground = pkg
                Enforcement.parts?.frontChanged()
                chip.show(null)
                counterDue = 0
                // The home screen shows the widget.
                if (pkg in host.essentials) widgetDue = 0
                // Back in the app, PartsService says it again.
                Enforcement.video = null
                report()
            }
            enforce()
        }
    }

    /** [PartsService] sees another part of an app, or none, or another video in it. */
    fun partChanged() {
        worker.post {
            report()
            enforce()
        }
    }

    /** What is in front: an app, or a part of it (`com.google.android.youtube/shorts`). */
    private fun inFront(): String? = foreground?.let { app ->
        Enforcement.part?.takeIf { it.first == app }?.let { "$app/${it.second}" } ?: app
    }

    override fun onInterrupt() {}

    override fun onDestroy() {
        Enforcement.service = null
        if (::worker.isInitialized) {
            host.unlisten(onCore)
            unregisterReceiver(screen)
            worker.removeCallbacksAndMessages(null)
            chip.show(null)
            worker.post { flush() }
            thread.quitSafely()
        }
        super.onDestroy()
    }

    // MARK: activity

    /**
     * Why nobody can be there, if so (ADR 0055). Android doesn't say when a
     * phone was last touched; its screen goes off by itself soon enough.
     */
    private fun away(): String? = when {
        !getSystemService(PowerManager::class.java).isInteractive -> "screen_off"
        getSystemService(KeyguardManager::class.java).isKeyguardLocked -> "locked"
        else -> null
    }

    private fun afk() = away() != null

    private fun report() {
        lastReport = SystemClock.elapsedRealtime()
        val targets = inFront()?.let {
            val video = if (Parts.section(it) != null) Enforcement.video else null
            listOf(jobj("kind" to "app", "platform_id" to it, "name" to AppCatalog.name(it), "video" to video))
        } ?: emptyList()
        val away = away()
        val params = jobj(
            "source" to "android",
            "kind" to "app",
            "state" to if (away == null) "active" else "afk",
            "away" to away,
            "targets" to targets,
        )
        try {
            host.call("activity.report", params)
        } catch (e: Exception) {
            Log.w(TAG, "report failed", e)
        }
    }

    private fun flush() {
        lastFlush = SystemClock.elapsedRealtime()
        try {
            host.flush()
        } catch (e: Exception) {
            Log.w(TAG, "flush failed", e)
        }
    }

    // MARK: extras of this phone (ADR 0050)

    private fun extras(now: Long) {
        val app = foreground?.takeIf { it !in host.essentials && !afk() }
        val kept = Extras.prefs(this)
        val every = kept.getInt(Extras.REMIND, 0)
        val counting by lazy { host.call("status") }

        val mode = kept.getString(Extras.COUNTER, null)
        if (app == null || mode == null) {
            chip.show(null)
        } else if (now >= counterDue) {
            val (text, soon) = counter(counting, mode == Extras.ALWAYS) ?: (null to false)
            chip.show(text)
            counterDue = now + if (soon) 0 else COUNTER_EVERY_MS
        }

        longUse.saw(now, app, every)?.let { minutes ->
            // Only where a budget counts: a book may take an hour.
            if (counting["budgets"].arr.none { it["counting"].bool == true }) return@let
            ClockblockApp.remind(this, "${AppCatalog.name(app ?: return@let)}: ${humanDuration(minutes * 60)} without a break")
        }

        if (now >= widgetDue && !afk()) {
            widgetDue = now + WIDGET_EVERY_MS
            TodayWidget.update(this)
        }
    }

    // MARK: enforcement

    /** What the core decides for an app or a part of one; null if it can't say. */
    private fun decided(target: String): JsonElement? = try {
        host.call("state.level", jobj("target" to jobj("kind" to "app", "platform_id" to target)))
    } catch (e: Exception) {
        Log.w(TAG, "level failed", e)
        null
    }

    private fun blocks(r: JsonElement?) = r["bypassed"].bool != true && levelOf(r["level"]) == Level.Block

    /** Whether a part that is blocked or paused is covered instead of left (ADR 0049). */
    private fun coveredThere(target: String, r: JsonElement): Boolean {
        // Not recognised any more, there is nothing to cover.
        if (Parts.part(target)?.covers != true || Parts.app(target) in Enforcement.partsLost) return false
        return blocks(r) || r["bypassed"].bool != true && levelOf(r["level"]) is Level.Friction
    }

    /** Someone tapped a cover: the reasons and the bypass, or the pause. */
    fun explain(target: String, mode: String) {
        worker.post { open(target, mode) }
    }

    private fun enforce() {
        val front = inFront() ?: return
        val app = Parts.app(front)
        if (app in host.essentials || afk()) return
        var pkg = front
        var r = decided(front) ?: return
        if (front != app && coveredThere(front, r)) {
            // PartsService covers that part; the app as a whole counts here.
            pkg = app
            r = decided(app) ?: return
        } else if (front != app && blocks(r)) {
            // Only this part: leave it, and the rest of the app stays usable.
            val whole = decided(app) ?: return
            if (!blocks(whole)) return leavePart(front)
            pkg = app
            r = whole
        }
        val level = levelOf(r["level"])
        if (r["bypassed"].bool == true || level == Level.Allow) {
            warned.remove(pkg)
            return
        }
        when (level) {
            Level.Warn -> if (warned.add(pkg)) {
                ClockblockApp.post(
                    this, AppCatalog.name(pkg),
                    "Close to its limit, or outside its time. Use it with intent.", pkg.hashCode(),
                )
            }
            is Level.Friction -> show(pkg, BlockActivity.PAUSE)
            Level.Block -> show(pkg, BlockActivity.BLOCK)
            Level.Allow -> {}
        }
    }

    /**
     * Goes back, out of a blocked part. Whoever is still or again in it a
     * moment later gets the block screen too, with the reasons and the bypass.
     */
    private fun leavePart(target: String) {
        val now = SystemClock.elapsedRealtime()
        val since = left?.takeIf { it.first == target }?.let { now - it.second }
        if (since != null && since < BACK_TAKES_MS) return
        left = target to now
        if (since != null && since < ONCE_EVERY_MS || !performGlobalAction(GLOBAL_ACTION_BACK)) {
            return show(target, BlockActivity.BLOCK)
        }
        main.post { Toast.makeText(this, "${AppCatalog.name(target)} is blocked now", Toast.LENGTH_LONG).show() }
    }

    /**
     * An app that is covered while it plays a video moves it to a floating
     * window, over the block screen. Pausing prevents that in ordinary
     * players, going back in those that play on, such as Shorts. True if
     * something was done, which takes a moment to show.
     */
    private fun stopVideo(app: String): Boolean {
        if (Enforcement.part?.first == app) return performGlobalAction(GLOBAL_ACTION_BACK)
        val audio = getSystemService(AudioManager::class.java)
        if (!audio.isMusicActive || !canFloat(app)) return false
        for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            audio.dispatchMediaKeyEvent(KeyEvent(action, KeyEvent.KEYCODE_MEDIA_PAUSE))
        }
        return performGlobalAction(GLOBAL_ACTION_BACK)
    }

    private fun canFloat(app: String): Boolean = floats.getOrPut(app) {
        try {
            packageManager.getPackageInfo(app, PackageManager.GET_ACTIVITIES).activities.orEmpty()
                .any { it.flags and SUPPORTS_PICTURE_IN_PICTURE != 0 }
        } catch (_: Exception) {
            false
        }
    }

    private fun show(pkg: String, mode: String) {
        if (Enforcement.covering == pkg) return
        val now = SystemClock.elapsedRealtime()
        // Already on its way: the block screen takes a moment to come up.
        shown?.let { (p, at) -> if (p == pkg && now - at < SHOWING_TAKES_MS) return }
        shown = pkg to now
        val wait = if (stopVideo(Parts.app(pkg))) BACK_SHOWS_MS else 0
        // Over the app, not after "home": the home transition would finish
        // last and cover the block screen. Leaving the block screen goes home.
        // The block screen is single-task: showing it again brings it back
        // (a pause keeps counting down) rather than starting over.
        main.postDelayed({ open(pkg, mode) }, wait)
    }

    private fun open(target: String, mode: String) = startActivity(
        Intent(this, BlockActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            .putExtra(BlockActivity.EXTRA_APP, target)
            .putExtra(BlockActivity.EXTRA_MODE, mode),
    )

    companion object {
        private const val TAG = "clockblock"
        private const val REPORT_EVERY_MS = 5_000L
        private const val FLUSH_EVERY_MS = 60_000L
        private const val COUNTER_EVERY_MS = 5_000L
        private const val WIDGET_EVERY_MS = 60_000L
        private const val BACK_TAKES_MS = 1_500L
        private const val BACK_SHOWS_MS = 400L
        private const val ONCE_EVERY_MS = 10_000L
        private const val SHOWING_TAKES_MS = 1_200L

        /** `ActivityInfo.FLAG_SUPPORTS_PICTURE_IN_PICTURE`, hidden from apps. */
        private const val SUPPORTS_PICTURE_IN_PICTURE = 0x400000
    }
}
