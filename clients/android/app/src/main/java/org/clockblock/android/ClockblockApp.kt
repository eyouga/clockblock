package org.clockblock.android

import android.Manifest
import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

class ClockblockApp : Application() {
    lateinit var host: CoreHost
        private set

    override fun onCreate() {
        super.onCreate()
        AppCatalog.init(this)
        host = CoreHost(this)
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_LIMITS, "Limits", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Budgets running low, limits reached, changes applied"
            },
        )
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_REMINDERS, "Reminders", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "After a long time in one app, if you turned that on"
            },
        )
        host.listen { e ->
            when (e.method) {
                "notice" -> notify(this, e.params)
                "state.changed", "rules.changed" -> if (FocusMode.wanted(this)) FocusMode.update(this)
            }
        }
        if (FocusMode.wanted(this)) FocusMode.update(this)
        startSync()
    }

    /**
     * Syncs with the server when enrolled (ADR 0039): the core decides when
     * (every 30 s, at once after an edit, less often while unreachable).
     * Its own thread: a sync can block on the network for a while.
     */
    private fun startSync() {
        val thread = HandlerThread("clockblock-sync").apply { start() }
        val handler = Handler(thread.looper)
        handler.post(object : Runnable {
            override fun run() {
                try {
                    host.call("sync.tick")
                } catch (e: Exception) {
                    Log.w("clockblock", "sync failed", e)
                }
                handler.postDelayed(this, 2000)
            }
        })
    }

    companion object {
        const val CHANNEL_LIMITS = "limits"
        const val CHANNEL_REMINDERS = "reminders"
        private const val REMINDER_STAYS_MS = 30_000L

        fun of(context: Context) = context.applicationContext as ClockblockApp

        /** A notice from the core, as a notification. */
        fun notify(context: Context, n: kotlinx.serialization.json.JsonElement) {
            val (title, text) = when (n["kind"].str) {
                "budget" -> {
                    val name = n["name"].str ?: "Budget"
                    val left = n["left_secs"].long
                    val resets = if (n["window"].str == "visit") {
                        "Closed for a few minutes."
                    } else {
                        "Resets in ${humanDuration(n["resets_in_secs"].long ?: 0)}."
                    }
                    if (!n["videos"].isNull) {
                        when (levelOf(n["level"])) {
                            is Level.Warn -> name to "Close to the last video"
                            is Level.Allow -> return
                            else -> name to "That was the last video. $resets"
                        }
                    } else when (levelOf(n["level"])) {
                        is Level.Warn -> name to (left?.let { "${humanDuration(it)} left" } ?: "Getting close to the limit")
                        is Level.Friction -> name to "Limit reached. A short pause, then one more minute."
                        is Level.Block -> name to "Time is up. $resets"
                        else -> return
                    }
                }
                "earned" -> "+${humanDuration(n["earned_secs"].long ?: 0)} on ${n["budget"].str ?: "a budget"}" to
                    "Earned with ${n["name"].str ?: "useful time"}." + (n["left_secs"].long?.let { " ${humanDuration(it)} left." } ?: "") +
                    (if (n["full"].bool == true) " That is all there is to earn for now." else "")
                "change_applied" -> "A waiting change applied" to (n["summary"].str ?: "")
                "bypass_ended" -> "Emergency bypass ended" to "Your rules apply again."
                "test_ended" -> "Test ended" to "Only your rules apply again."
                "sync_refused" -> "Changes undone" to (n["message"].str ?: "The server refused your last changes.")
                else -> return
            }
            post(context, title, text, (n["rule"].str ?: n["kind"].str ?: "x").hashCode())
        }

        /** A reminder of long use: it goes away by itself. */
        fun remind(context: Context, title: String) =
            post(context, title, "Is this still what you want to do?", CHANNEL_REMINDERS.hashCode(), CHANNEL_REMINDERS)

        fun post(context: Context, title: String, text: String, id: Int, channel: String = CHANNEL_LIMITS) {
            if (Build.VERSION.SDK_INT >= 33 &&
                ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
                PackageManager.PERMISSION_GRANTED
            ) {
                return
            }
            val open = PendingIntent.getActivity(
                context, 0, Intent(context, MainActivity::class.java),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            val notif = NotificationCompat.Builder(context, channel)
                .setPriority(if (channel == CHANNEL_REMINDERS) NotificationCompat.PRIORITY_HIGH else NotificationCompat.PRIORITY_DEFAULT)
                .setTimeoutAfter(if (channel == CHANNEL_REMINDERS) REMINDER_STAYS_MS else 0)
                .setSmallIcon(R.drawable.ic_notification)
                .setContentTitle(title)
                .setContentText(text)
                .setStyle(NotificationCompat.BigTextStyle().bigText(text))
                .setContentIntent(open)
                .setAutoCancel(true)
                .build()
            NotificationManagerCompat.from(context).notify(id, notif)
        }
    }
}
