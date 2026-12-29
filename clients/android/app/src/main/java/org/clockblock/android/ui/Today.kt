// Today: screen time so far, budgets, what is limited now, setup problems.

package org.clockblock.android.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Replay
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.AccessibilityNew
import androidx.compose.material.icons.outlined.BarChart
import androidx.compose.material.icons.outlined.Bolt
import androidx.compose.material.icons.outlined.CenterFocusStrong
import androidx.compose.material.icons.outlined.Devices
import androidx.compose.material.icons.outlined.FiberManualRecord
import androidx.compose.material.icons.outlined.GppMaybe
import androidx.compose.material.icons.outlined.HourglassTop
import androidx.compose.material.icons.outlined.NotificationsOff
import androidx.compose.material.icons.outlined.Science
import androidx.compose.material.icons.outlined.Shield
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import org.clockblock.android.AppCatalog
import org.clockblock.android.Level
import org.clockblock.android.Parts
import org.clockblock.android.arr
import org.clockblock.android.bool
import org.clockblock.android.get
import org.clockblock.android.humanDuration
import org.clockblock.android.isNull
import org.clockblock.android.jobj
import org.clockblock.android.leftText
import org.clockblock.android.levelOf
import org.clockblock.android.levelText
import org.clockblock.android.long
import org.clockblock.android.str
import java.text.DateFormat
import java.util.Date

@Composable
fun TodayScreen(m: ControlCenter) {
    val context = LocalContext.current
    var notifAsked by remember { mutableStateOf(false) }
    val askNotif = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { notifAsked = true }
    val notifOff = Build.VERSION.SDK_INT >= 33 && !notifAsked &&
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED

    Column(
        Modifier.verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        Row(verticalAlignment = Alignment.Bottom) {
            Column(Modifier.weight(1f)) {
                Text("Today", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold)
                Secondary(DateFormat.getDateInstance(DateFormat.FULL).format(Date()))
            }
            Column(horizontalAlignment = Alignment.End) {
                Text(
                    humanDuration(m.todayScreen["total_secs"].long ?: 0),
                    style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold,
                )
                val several = m.todayScreen["devices"].arr.count { (it["secs"].long ?: 0) > 0 } > 1
                Secondary(if (several) "screen time, all devices" else "screen time")
                val back = m.status["turned_back"].long ?: 0
                if (back > 0) Secondary(if (back == 1L) "turned back once" else "turned back $back times")
            }
        }
        if (!m.tracking) {
            Callout(
                Icons.Outlined.AccessibilityNew, Red,
                "Clockblock is not tracking or enforcing anything yet. Turn it on in Accessibility settings: it only learns which app is in front, never what is on screen.",
                "Turn on",
            ) { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
            Callout(
                Icons.Outlined.GppMaybe, Orange,
                "If Android says the setting is restricted: open App info, tap ⋮, then “Allow restricted settings”, and try again.",
                "App info",
            ) {
                context.startActivity(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            }
        }
        val parts = m.partsNamed.filter { Parts.app(it) in Parts.apps }
        if (m.tracking && !m.partsOn && parts.isNotEmpty()) {
            Callout(
                Icons.Outlined.AccessibilityNew, Orange,
                "Your rules need to know what is open in ${parts.map { AppCatalog.name(Parts.app(it)) }.distinct().joinToString()}: " +
                    "its parts, such as Shorts, or which video. Clockblock can't tell yet. " +
                    "Turn on “Clockblock: parts of apps” in Accessibility settings.",
                "Turn on",
            ) { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        }
        if (notifOff) {
            Callout(Icons.Outlined.NotificationsOff, Orange, "Allow notifications to hear when a budget runs low.", "Allow") {
                askNotif.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }
        val defaultLevel = m.status["default_level"]
        if (!defaultLevel.isNull && defaultLevel != JsonPrimitive("allow")) {
            Callout(Icons.Outlined.CenterFocusStrong, Purple, "Focus mode is on: only what your focus rule allows works.")
        }
        if (m.devOn) {
            Callout(
                Icons.Outlined.Build, Orange,
                "Dev mode is on: every change applies at once. Turn it off in More → Settings → Developer.",
            )
        }
        if (m.sharing["asks"].bool == true) {
            Callout(Icons.Outlined.Devices, Blue, "Your devices can show each other's timeline.", "Choose") { m.open(Page.Timeline) }
        }
        val test = m.status["test"]
        if (!test.isNull) {
            val names = test["targets"].arr.joinToString(", ") { t ->
                t["host"].str ?: AppCatalog.name(t["platform_id"].str ?: "")
            }
            Callout(
                Icons.Outlined.Science, Blue,
                "Test: ${levelText(test["level"])} on $names, ${leftText(test["left_secs"].long ?: 0)} left. Open it to see it enforced.",
                "End test",
            ) { m.endTest() }
        }
        val bypass = m.status["bypass"]
        if (!bypass.isNull) {
            Callout(
                Icons.Outlined.GppMaybe, Red,
                "Emergency bypass: ${leftText(bypass["left_secs"].long ?: 0)} left. “${bypass["reason"].str ?: ""}”",
                "End now",
            ) { m.endBypass() }
        }
        SectionCard("Budgets", Icons.Outlined.HourglassTop) {
            val budgets = m.status["budgets"].arr
            if (budgets.isEmpty()) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Secondary("No budgets yet.", Modifier.weight(1f))
                    TextButton({ m.addRule("budget") }) { Text("Add a budget") }
                }
            }
            budgets.forEach { BudgetRow(m, it) }
        }
        SectionCard("In effect now", Icons.Outlined.Bolt) {
            // `active` is schedules and focus; a budget running out limits too.
            val active = m.status["budgets"].arr.filter { levelOf(it["level"]) != Level.Allow } + m.status["active"].arr
            if (active.isEmpty()) Secondary("Nothing is limited right now.")
            active.forEach { a ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(8.dp).clip(CircleShape).background(levelColor(a["level"])))
                    Spacer(Modifier.width(10.dp))
                    Text(a["name"].str ?: "", Modifier.weight(1f))
                    Secondary(org.clockblock.android.levelText(a["level"]))
                }
            }
        }
        SectionCard("Most used today", Icons.Outlined.BarChart) {
            val items = (m.todayScreen["apps"].arr + m.todayScreen["domains"].arr)
                .sortedByDescending { it["secs"].long ?: 0 }.take(6)
            if (items.isEmpty()) Secondary("Nothing recorded yet today.")
            items.forEach { t ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    TargetView(m, targetRef(t["target"]), Modifier.weight(1f))
                    Secondary(humanDuration(t["secs"].long ?: 0))
                }
            }
            TextButton({
                m.setRange(Span.Day, null)
                m.show(Tab.ScreenTime)
            }) { Text("Open screen time") }
        }
        SectionCard("Devices", Icons.Outlined.Devices) {
            val sources = m.status["sources"].arr
            if (sources.isEmpty()) Secondary("No activity source yet.")
            sources.forEach { s ->
                val alive = s["alive"].bool == true
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(
                        Icons.Outlined.FiberManualRecord, null, Modifier.size(12.dp),
                        tint = if (alive) Green else MaterialTheme.colorScheme.outline,
                    )
                    Spacer(Modifier.width(10.dp))
                    Text(sourceName(s), Modifier.weight(1f))
                    Secondary(if (alive) s["state"].str ?: "" else "gone")
                }
            }
        }
        if (m.pending.isNotEmpty()) {
            val n = m.pending.size
            Callout(Icons.Outlined.HourglassTop, Orange, "$n looser change${if (n == 1) " is" else "s are"} waiting.", "Show") {
                m.open(Page.Changes)
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            if (test.isNull) {
                TextButton({ m.showTest = true }) {
                    Icon(Icons.Outlined.Science, null)
                    Spacer(Modifier.width(6.dp))
                    Text("Test blocking…")
                }
            }
            if (bypass.isNull) {
                TextButton({ m.showBypass = true }) {
                    Icon(Icons.Outlined.Shield, null)
                    Spacer(Modifier.width(6.dp))
                    Text("Emergency bypass…")
                }
            }
        }
    }
}

private fun sourceName(s: JsonElement): String {
    val name = s["source"].str ?: "?"
    val pretty = mapOf("android" to "This phone", "macos" to "Mac", "zen" to "Zen", "firefox" to "Firefox")[name]
        ?: name.replaceFirstChar { it.uppercase() }
    val t = s["targets"].arr.firstOrNull()
    t?.get("platform_id")?.str?.let { return "$pretty — ${AppCatalog.name(it)}" }
    t?.get("host")?.str?.let { return "$pretty — $it" }
    return pretty
}

/** `{kind: app, platform_id}` (core Target) → `{app: id}` (rule target). */
fun targetRef(t: JsonElement): JsonElement =
    t["platform_id"].str?.let { jobj("app" to it) }
        ?: t["host"].str?.let { jobj("domain" to it) }
        ?: jobj()

/** The part of a combined budget other devices used, from a minute up. */
fun usedElsewhere(b: JsonElement): String? =
    b["videos"]["elsewhere"].long?.takeIf { it > 0 }?.toString()
        ?: b["elsewhere_secs"].long?.takeIf { it >= 60 }?.let { humanDuration(it) }

/** What a budget used and allows: seconds, or videos (ADR 0047). */
fun budgetUse(b: JsonElement): Pair<Long, Long> {
    val v = b["videos"]
    val (used, limit) = if (v.isNull) b["used_secs"] to b["limit_secs"] else v["used"] to v["limit"]
    return (used.long ?: 0) to maxOf(1, limit.long ?: 1)
}

fun budgetText(b: JsonElement): String {
    val (used, limit) = budgetUse(b)
    if (b["videos"].isNull) return "${humanDuration(used)} of ${humanDuration(limit)}"
    return "$used of $limit video${if (limit == 1L) "" else "s"}"
}

/**
 * "+10 min · 12 min from before · 4 min of 10 min toward 5 min more", or "14 of
 * 20 cards toward…", for one of a budget's `earning`.
 */
fun earningText(e: JsonElement): String {
    fun n(k: String) = e[k].long ?: 0
    val earned = n("earned_secs")
    val every = maxOf(1, n("every"))
    val done = n("done") % every
    val have = if (earned > 0) "+${humanDuration(earned)}" else null
    val kept = n("kept_secs").takeIf { it > 0 }?.let { "${humanDuration(it)} from before" }
    // Said before someone saves up for nothing (ADR 0053).
    val full = e["keep_secs"].long?.takeIf { n("later_secs") >= it }?.let { "more doesn't stay: ${humanDuration(it)} is the most" }
    if (earned >= n("at_most_secs")) return listOfNotNull(have, kept, "all there is to earn").joinToString(" · ")
    val more = minOf(n("gives_secs"), n("at_most_secs") - earned)
    val toward = e["unit"].str?.let { "$done of $every $it" } ?: "${humanDuration(done)} of ${humanDuration(every)}"
    val next = "$toward toward ${humanDuration(more)} more"
    return listOfNotNull(have, kept, next, full).joinToString(" · ")
}

@Composable
fun BudgetRow(m: ControlCenter, b: JsonElement) {
    val (used, limit) = budgetUse(b)
    val level = b["level"]
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { b["rule"].str?.let { m.open(Page.Rule(it)) } },
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (b["counting"].bool == true) {
                Icon(Icons.Outlined.FiberManualRecord, "Counting now", Modifier.size(12.dp), tint = Red)
                Spacer(Modifier.width(6.dp))
            }
            Text(b["name"].str ?: "", Modifier.weight(1f), fontWeight = FontWeight.Medium)
            Text(budgetText(b))
            if (m.devOn && used > 0) {
                androidx.compose.material3.IconButton({ m.resetUsage(b["rule"].str) }, Modifier.size(32.dp)) {
                    Icon(Icons.Outlined.Replay, "Dev mode: put this budget back to zero", Modifier.size(18.dp))
                }
            }
        }
        val color = when {
            used >= limit -> Red
            used >= 0.8 * limit -> Orange
            else -> MaterialTheme.colorScheme.primary
        }
        ShareBar(used.toDouble() / limit, color)
        usedElsewhere(b)?.let { Secondary("$it on other devices") }
        b["earning"].arr.forEach { Secondary("${it["name"].str}: ${earningText(it)}") }
        Row {
            Secondary(
                if (b["window"].str == "visit") "Each time you open it" else "Resets in ${humanDuration(b["resets_in_secs"].long ?: 0)}",
                Modifier.weight(1f),
            )
            if (level != JsonPrimitive("allow")) {
                Text(
                    org.clockblock.android.levelText(level),
                    style = MaterialTheme.typography.labelSmall,
                    color = levelColor(level),
                    modifier = Modifier.clip(RoundedCornerShape(50)).background(levelColor(level).copy(alpha = 0.15f))
                        .padding(horizontal = 8.dp, vertical = 2.dp),
                )
            }
        }
    }
}
