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
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import android.view.accessibility.AccessibilityEvent
import android.view.inputmethod.InputMethodManager
import java.util.concurrent.ConcurrentHashMap

/** State shared by the service and the block screen. */
object Enforcement {
    /** Apps whose pause was sat through, with the level it was for. */
    val passed = ConcurrentHashMap<String, String>()

    @Volatile var service: ActivityService? = null

    /** The app the block screen is in front of, while it is. */
    @Volatile var covering: String? = null

    fun enabled(context: Context): Boolean {
        val me = ComponentName(context, ActivityService::class.java)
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
    private var lastReport = 0L
    private var lastFlush = 0L
    private val warned = mutableSetOf<String>()
    private var shown: Pair<String, Long>? = null
    private var ignored: Set<String> = emptySet()

    private val onCore: (CoreEvent) -> Unit = { e ->
        if (e.method == "state.changed") worker.post { enforce(foreground) }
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
            enforce(foreground)
            if (now - lastReport >= REPORT_EVERY_MS) report()
            if (now - lastFlush >= FLUSH_EVERY_MS) flush()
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
        if (pkg in ignored) return
        worker.post {
            if (pkg != foreground) {
                foreground = pkg
                report()
            }
            enforce(pkg)
        }
    }

    override fun onInterrupt() {}

    override fun onDestroy() {
        Enforcement.service = null
        if (::worker.isInitialized) {
            host.unlisten(onCore)
            unregisterReceiver(screen)
            worker.removeCallbacksAndMessages(null)
            worker.post { flush() }
            thread.quitSafely()
        }
        super.onDestroy()
    }

    // MARK: activity

    private fun afk(): Boolean {
        val pm = getSystemService(PowerManager::class.java)
        val km = getSystemService(KeyguardManager::class.java)
        return !pm.isInteractive || km.isKeyguardLocked
    }

    private fun report() {
        lastReport = SystemClock.elapsedRealtime()
        val targets = foreground?.let {
            listOf(jobj("kind" to "app", "platform_id" to it, "name" to AppCatalog.name(it)))
        } ?: emptyList()
        val params = jobj(
            "source" to "android",
            "kind" to "app",
            "state" to if (afk()) "afk" else "active",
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

    // MARK: enforcement

    private fun enforce(pkg: String?) {
        if (pkg == null || pkg in host.essentials || afk()) return
        val r = try {
            host.call("state.level", jobj("target" to jobj("kind" to "app", "platform_id" to pkg)))
        } catch (e: Exception) {
            Log.w(TAG, "level failed", e)
            return
        }
        val level = levelOf(r["level"])
        if (r["bypassed"].bool == true || level == Level.Allow) {
            warned.remove(pkg)
            Enforcement.passed.remove(pkg)
            return
        }
        when (level) {
            Level.Warn -> if (warned.add(pkg)) {
                ClockblockApp.post(
                    this, AppCatalog.name(pkg),
                    "Close to its limit, or outside its time. Use it with intent.", pkg.hashCode(),
                )
            }
            is Level.Friction ->
                if (Enforcement.passed[pkg] != r["level"].toString()) show(pkg, BlockActivity.PAUSE, level.seconds, r["level"].toString())
            Level.Block -> show(pkg, BlockActivity.BLOCK, 0, r["level"].toString())
            Level.Allow -> {}
        }
    }

    private fun show(pkg: String, mode: String, seconds: Int, levelKey: String) {
        if (Enforcement.covering == pkg) return
        val now = SystemClock.elapsedRealtime()
        // Already on its way: the block screen takes a moment to come up.
        shown?.let { (p, at) -> if (p == pkg && now - at < 700) return }
        shown = pkg to now
        // Over the app, not after "home": the home transition would finish
        // last and cover the block screen. Leaving the block screen goes home.
        // The block screen is single-task: showing it again brings it back
        // (a pause keeps counting down) rather than starting over.
        main.post {
            startActivity(
                Intent(this, BlockActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    .putExtra(BlockActivity.EXTRA_APP, pkg)
                    .putExtra(BlockActivity.EXTRA_MODE, mode)
                    .putExtra(BlockActivity.EXTRA_SECONDS, seconds)
                    .putExtra(BlockActivity.EXTRA_LEVEL, levelKey),
            )
        }
    }

    companion object {
        private const val TAG = "clockblock"
        private const val REPORT_EVERY_MS = 5_000L
        private const val FLUSH_EVERY_MS = 60_000L
    }
}
