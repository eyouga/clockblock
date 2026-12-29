// The home screen widget: screen time today and the budgets (ADR 0050).

package org.clockblock.android

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.util.Log
import android.widget.RemoteViews
import kotlinx.serialization.json.JsonElement
import kotlin.concurrent.thread

class TodayWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        val pending = goAsync()
        thread {
            try {
                update(context)
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        private const val MOST = 5

        /** Asks the launcher to add one; false if it can't be asked. */
        fun add(context: Context): Boolean {
            val manager = AppWidgetManager.getInstance(context) ?: return false
            return manager.isRequestPinAppWidgetSupported &&
                manager.requestPinAppWidget(ComponentName(context, TodayWidget::class.java), null, null)
        }

        /** Draws every widget of ours again, if there are any. Off the main thread. */
        fun update(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            val ids = manager.getAppWidgetIds(ComponentName(context, TodayWidget::class.java))
            if (ids.isEmpty()) return
            try {
                val host = ClockblockApp.of(context).host
                val total = host.call("screentime.get")["total_secs"].long ?: 0
                manager.updateAppWidget(ids, draw(context, total, host.call("status")))
            } catch (e: Exception) {
                Log.w("clockblock", "widget failed", e)
            }
        }

        private fun draw(context: Context, total: Long, status: JsonElement): RemoteViews {
            val views = RemoteViews(context.packageName, R.layout.widget_today)
            views.setTextViewText(R.id.total, humanDuration(total))
            views.removeAllViews(R.id.budgets)
            val budgets = status["budgets"].arr.sortedByDescending(::shareUsed)
            for (b in budgets.take(MOST)) {
                val row = RemoteViews(context.packageName, R.layout.widget_budget)
                row.setTextViewText(R.id.name, b["name"].str ?: "")
                row.setTextViewText(R.id.left, leftOf(b))
                row.setProgressBar(R.id.bar, 100, (100 * shareUsed(b)).toInt().coerceIn(0, 100), false)
                views.addView(R.id.budgets, row)
            }
            views.setOnClickPendingIntent(
                R.id.widget,
                PendingIntent.getActivity(
                    context, 0, Intent(context, MainActivity::class.java),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                ),
            )
            return views
        }
    }
}
