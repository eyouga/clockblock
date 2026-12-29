// What this phone does while a focus rule is on (ADR 0052): Do Not Disturb and
// black and white, as a mode of our own that Android runs. The user sees it
// among the phone's modes, says there what comes through, and can end it.

package org.clockblock.android

import android.app.AlarmManager
import android.app.AutomaticZenRule
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.service.notification.Condition
import android.service.notification.ZenDeviceEffects
import android.util.Log
import androidx.annotation.RequiresApi
import java.util.concurrent.Executors

object FocusMode {
    const val QUIET = "focus quiet"
    const val GRAY = "focus gray"
    private const val RULE = "focus rule"

    val canQuiet = Build.VERSION.SDK_INT >= 29
    val canGray = Build.VERSION.SDK_INT >= 35

    private val worker = Executors.newSingleThreadExecutor()

    fun allowed(context: Context) =
        context.getSystemService(NotificationManager::class.java).isNotificationPolicyAccessGranted

    fun wanted(context: Context) =
        Extras.prefs(context).let { it.getBoolean(QUIET, false) || canGray && it.getBoolean(GRAY, false) }

    /** Brings the mode in line with the settings and the rules, on a thread of its own. */
    fun update(context: Context, done: () -> Unit = {}) {
        val app = context.applicationContext
        worker.execute {
            try {
                if (Build.VERSION.SDK_INT >= 29) apply(app)
            } catch (e: Exception) {
                Log.w("clockblock", "focus mode failed", e)
            } finally {
                done()
            }
        }
    }

    @RequiresApi(29)
    private fun apply(context: Context) {
        val nm = context.getSystemService(NotificationManager::class.java)
        if (!nm.isNotificationPolicyAccessGranted) return alarm(context, null)
        val kept = Extras.prefs(context)
        val known = kept.getString(RULE, null)
        val had = known?.let { nm.getAutomaticZenRule(it) }
        if (!wanted(context)) {
            if (had != null) nm.removeAutomaticZenRule(known)
            kept.edit().remove(RULE).apply()
            return alarm(context, null)
        }
        val rule = rule(context, kept.getBoolean(QUIET, false), kept.getBoolean(GRAY, false), had)
        val id = if (had == null) {
            nm.addAutomaticZenRule(rule).also { kept.edit().putString(RULE, it).apply() }
        } else {
            if (had != rule) nm.updateAutomaticZenRule(known, rule)
            known
        }
        val status = ClockblockApp.of(context).host.call("status")
        val focus = status["active"].arr.firstOrNull { it["kind"].str == "focus" }
        val state = if (focus != null) Condition.STATE_TRUE else Condition.STATE_FALSE
        val text = focus?.get("name").str ?: "No focus rule is on"
        // Android ignores a repeated "on" once the user ended the mode: it
        // stays off until the next focus.
        nm.setAutomaticZenRuleState(
            id,
            if (canGray) Condition(CONDITION, text, state, Condition.SOURCE_SCHEDULE) else Condition(CONDITION, text, state),
        )
        alarm(context, status["focus_changes_in_secs"].long)
    }

    @RequiresApi(29)
    private fun rule(context: Context, quiet: Boolean, gray: Boolean, had: AutomaticZenRule?): AutomaticZenRule {
        val filter = if (quiet) NotificationManager.INTERRUPTION_FILTER_PRIORITY else NotificationManager.INTERRUPTION_FILTER_ALL
        val settings = ComponentName(context, MainActivity::class.java)
        if (Build.VERSION.SDK_INT < 35) {
            return AutomaticZenRule("Clockblock focus", null, settings, CONDITION, null, filter, had?.isEnabled ?: true)
        }
        val effects = ZenDeviceEffects.Builder().setShouldDisplayGrayscale(gray).build()
        // What the user changed in the phone's settings stays.
        val b = had?.let { AutomaticZenRule.Builder(it) } ?: AutomaticZenRule.Builder("Clockblock focus", CONDITION)
            .setConfigurationActivity(settings)
            .setType(AutomaticZenRule.TYPE_OTHER)
            .setTriggerDescription("While a focus rule is on")
            .setManualInvocationAllowed(false)
        return b.setInterruptionFilter(filter).setDeviceEffects(effects).build()
    }

    /** A phone asleep doesn't notice that focus begins. */
    private fun alarm(context: Context, secs: Long?) {
        val alarms = context.getSystemService(AlarmManager::class.java)
        val go = PendingIntent.getBroadcast(
            context, 0, Intent(context, FocusAlarm::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        if (secs == null) return alarms.cancel(go)
        alarms.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + (secs + 1) * 1000, go)
    }

    private val CONDITION: Uri = Uri.parse("condition://org.clockblock.android/focus")
}

class FocusAlarm : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val pending = goAsync()
        FocusMode.update(context) { pending.finish() }
    }
}
