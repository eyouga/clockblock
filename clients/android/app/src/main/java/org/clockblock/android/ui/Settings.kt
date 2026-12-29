// Settings, and the More tab that leads to them.

package org.clockblock.android.ui

import android.content.Intent
import android.content.SharedPreferences
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.AccessibilityNew
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Category
import androidx.compose.material.icons.outlined.Cloud
import androidx.compose.material.icons.outlined.DoNotDisturbOn
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Badge
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import org.clockblock.android.AppCatalog
import org.clockblock.android.BuildConfig
import org.clockblock.android.Enforcement
import org.clockblock.android.Extras
import org.clockblock.android.FocusMode
import org.clockblock.android.JB
import org.clockblock.android.PartsService
import org.clockblock.android.TodayWidget
import org.clockblock.android.arr
import org.clockblock.android.get
import org.clockblock.android.humanDuration
import org.clockblock.android.int
import org.clockblock.android.jobj
import org.clockblock.android.parseDuration
import org.clockblock.android.str
import org.clockblock.android.with

@Composable
fun MoreScreen(m: ControlCenter) {
    val context = LocalContext.current
    Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        SectionCard {
            NavRow(Icons.Outlined.Category, "Categories", "${m.categoryIds.size} groups of apps and sites") { m.open(Page.Categories) }
            HorizontalDivider()
            NavRow(Icons.Outlined.History, "Changes", "Waiting changes and history", badge = m.pending.size) { m.open(Page.Changes) }
            HorizontalDivider()
            NavRow(Icons.Outlined.Settings, "Settings", "Day start, delays, bypass, rules file") { m.open(Page.Settings) }
        }
        SectionCard("This phone") {
            NavRow(
                Icons.Outlined.AccessibilityNew, "Tracking and blocking",
                if (m.tracking) "On" else "Off: turn on Clockblock in Accessibility",
            ) { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
            HorizontalDivider()
            NavRow(Icons.Outlined.Cloud, "Server", syncSummary(m)) { m.open(Page.Server) }
        }
        val server = m.sync["server"].str?.substringAfter("://")
        Secondary(
            "Clockblock ${BuildConfig.VERSION_NAME} · " +
                if (m.enrolled && server != null) "rules sync with $server." else "everything stays on this phone.",
        )
    }
}

@Composable
fun NavRow(icon: ImageVector, title: String, subtitle: String, badge: Int = 0, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, tint = MaterialTheme.colorScheme.primary)
        Spacer(Modifier.width(16.dp))
        Column(Modifier.weight(1f)) {
            Text(title)
            Secondary(subtitle)
        }
        if (badge > 0) Badge { Text("$badge") }
        Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = MaterialTheme.colorScheme.outline)
    }
}

@Composable
fun SettingsScreen(m: ControlCenter) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val s = m.settings
    var editingDayStart by remember { mutableStateOf(false) }
    val exportLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/yaml")) { uri ->
        if (uri != null) {
            scope.launch {
                val text = m.exportText() ?: return@launch
                withContext(Dispatchers.IO) {
                    context.contentResolver.openOutputStream(uri)?.use { it.write(text.toByteArray()) }
                }
            }
        }
    }
    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            scope.launch {
                val text = withContext(Dispatchers.IO) {
                    context.contentResolver.openInputStream(uri)?.use { it.readBytes().decodeToString() }
                }
                if (text != null) m.importText(text)
            }
        }
    }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        m.pending("settings", "settings")?.let { WaitingCallout(m, it) }
        SectionCard(footer = "Daily budgets reset then, and screen time counts late nights in the day before.") {
            LabeledRow("A day starts at") {
                TextButton({ editingDayStart = true }) { Text(s.text("day_start", "04:00"), style = MaterialTheme.typography.titleMedium) }
            }
        }
        SectionCard("When changes apply", footer = "Making looser changes faster is itself a looser change, so it waits too.") {
            PolicyPicker("Stricter changes", s.field("policy").field("tighten"))
            HorizontalDivider()
            PolicyPicker("Looser changes", s.field("policy").field("loosen"))
        }
        val bypass = s.field("bypass")
        SectionCard("Emergency bypass") {
            val minLen = bypass.value["min_reason_len"].int ?: 10
            LabeledRow("Reason of at least $minLen characters") {
                OutlinedButton({ bypass.set(bypass.value.with("min_reason_len", JsonPrimitive(maxOf(0, minLen - 5)))) }) { Text("−") }
                Spacer(Modifier.width(6.dp))
                OutlinedButton({ bypass.set(bypass.value.with("min_reason_len", JsonPrimitive(minOf(200, minLen + 5)))) }) { Text("+") }
            }
            DurationField("Default length", bypass.seconds("default_duration", 900), { bypass.setSeconds("default_duration", it) })
            DurationField("Longest", bypass.seconds("max_duration", 3600), { bypass.setSeconds("max_duration", it) })
            DurationField("Wait before it starts", bypass.seconds("delay", 0), { bypass.setSeconds("delay", it) })
        }
        PausesSection(s.field("pause"))
        AppListSection(
            "Focus mode never blocks", s.field("focus_exempt_apps"),
            "The phone, settings, the launcher, keyboards and clockblock are always left alone.",
        )
        PartsSection(m)
        ExtrasSection()
        TimelineSection(m)
        if (m.devAvailable) DevSection(m)
        SectionCard("Rules file", footer = "The same rules as a YAML file, for backups or editing by hand. Importing shows what changes before saving.") {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton({ exportLauncher.launch("clockblock.yaml") }) { Text("Export…") }
                OutlinedButton({ importLauncher.launch(arrayOf("*/*")) }) { Text("Import…") }
            }
        }
    }
    if (editingDayStart) {
        TimeDialog(s.text("day_start", "04:00"), { editingDayStart = false }) {
            s.setText("day_start", it)
            editingDayStart = false
        }
    }
}

/** What this phone does on its own (ADR 0050). */
@Composable
private fun ExtrasSection() {
    val context = LocalContext.current
    val kept = remember { Extras.prefs(context) }
    var counter by remember { mutableStateOf(kept.getString(Extras.COUNTER, null) ?: "off") }
    var remind by remember { mutableStateOf(kept.getInt(Extras.REMIND, 0)) }
    var instead by remember { mutableStateOf(Extras.instead(context)) }
    SectionCard("While you use an app", footer = "In apps a budget counts, on this phone only.") {
        Choice(
            "Show what is left of the budget", counter,
            listOf("off" to "Off", Extras.NEAR_END to "When little is left", Extras.ALWAYS to "Always"),
        ) {
            counter = it
            kept.edit().putString(Extras.COUNTER, it.takeIf { c -> c != "off" }).apply()
        }
        Choice(
            "Remind me when I stay in one app", "$remind",
            listOf("0" to "Off") + listOf(5, 10, 15, 20, 30, 45, 60).map { "$it" to "Every ${humanDuration(it * 60L)}" },
        ) {
            remind = it.toInt()
            kept.edit().putInt(Extras.REMIND, remind).apply()
        }
    }
    if (FocusMode.canQuiet) FocusSection(kept)
    SectionCard("Widget", footer = "Screen time today and what is left of your budgets, on the home screen.") {
        var refused by remember { mutableStateOf(false) }
        OutlinedButton({ refused = !TodayWidget.add(context) }) { Text("Add to the home screen…") }
        if (refused) Secondary("Your launcher can't be asked. Hold a finger on the home screen and look for Clockblock under Widgets.")
    }
    AppListSection(
        "Open instead",
        JB({ JsonArray(instead.map(::JsonPrimitive)) }) { v ->
            instead = v.arr.mapNotNull { it.str }.take(3)
            Extras.setInstead(context, instead)
        },
        "Up to three apps that pauses and block screens offer you, such as a book or Anki.",
    )
}

/** What the phone does while a focus rule is on (ADR 0052). */
@Composable
private fun FocusSection(kept: SharedPreferences) {
    val context = LocalContext.current
    var quiet by remember { mutableStateOf(kept.getBoolean(FocusMode.QUIET, false)) }
    var gray by remember { mutableStateOf(kept.getBoolean(FocusMode.GRAY, false)) }
    var allowed by remember { mutableStateOf(FocusMode.allowed(context)) }
    LifecycleResumeEffect(Unit) {
        allowed = FocusMode.allowed(context)
        if (allowed && FocusMode.wanted(context)) FocusMode.update(context)
        onPauseOrDispose {}
    }
    SectionCard(
        "While a focus rule is on",
        footer = "Android does both, as a mode called “Clockblock focus”. Whose calls and which apps still come through is up to the phone's own settings.",
    ) {
        fun set(key: String, on: Boolean) {
            kept.edit().putBoolean(key, on).apply()
            FocusMode.update(context)
        }
        SwitchRow("Do Not Disturb", quiet) { quiet = it; set(FocusMode.QUIET, it) }
        if (FocusMode.canGray) SwitchRow("Black and white screen", gray) { gray = it; set(FocusMode.GRAY, it) }
        if ((quiet || gray) && !allowed) {
            HorizontalDivider()
            NavRow(Icons.Outlined.DoNotDisturbOn, "Allow Clockblock to do this", "Turn it on in the list that opens") {
                context.startActivity(Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
        }
    }
}

/** Rules on a part of an app, such as Shorts (ADR 0045). */
@Composable
private fun PartsSection(m: ControlCenter) {
    val context = LocalContext.current
    val kept = remember { PartsService.prefs(context) }
    var strict by remember { mutableStateOf(kept.getBoolean(PartsService.STRICT, false)) }
    var hideTabs by remember { mutableStateOf(kept.getBoolean(PartsService.HIDE_TABS, true)) }
    val lost = Enforcement.partsLost.map { AppCatalog.name(it) }
    SectionCard(
        "Parts of apps",
        footer = "Lets a rule cover Shorts or the home feed and leave the rest of YouTube alone. It needs an accessibility service of its own that may " +
            "read the screen. Clockblock only asks it which views are there and which tab is chosen, in apps whose parts your rules name, and how " +
            "far a list of videos was scrolled, where they count videos.",
    ) {
        NavRow(
            Icons.Outlined.AccessibilityNew, "Tell parts apart",
            when {
                !m.partsOn -> "Off: turn on “Clockblock: parts of apps”"
                lost.isNotEmpty() -> "Not working in ${lost.joinToString()} since an update"
                else -> "On"
            },
        ) { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        HorizontalDivider()
        SwitchRow("Hide the button that leads to a blocked part", hideTabs) {
            hideTabs = it
            kept.edit().putBoolean(PartsService.HIDE_TABS, it).apply()
        }
        SwitchRow("If an update breaks it, apply the rule to the whole app", strict) {
            strict = it
            kept.edit().putBoolean(PartsService.STRICT, it).apply()
        }
    }
}

@Composable
private fun PolicyPicker(title: String, policy: JB) {
    val delay = policy.value["delayed"].str?.let { parseDuration(it) }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(title)
        Segmented(if (delay != null) "delayed" else "immediate", listOf("immediate" to "Right away", "delayed" to "After a delay")) {
            policy.set(if (it == "delayed") jobj("delayed" to "24h") else JsonPrimitive("immediate"))
        }
        if (delay != null) {
            val hours = maxOf(1, delay / 3600)
            LabeledRow("Wait ${humanDuration(delay)}") {
                OutlinedButton({ policy.set(jobj("delayed" to "${maxOf(1, hours - 1)}h")) }) { Text("−") }
                Spacer(Modifier.width(6.dp))
                OutlinedButton({ policy.set(jobj("delayed" to "${minOf(168, hours + 1)}h")) }) { Text("+") }
            }
        }
    }
}

@Composable
private fun AppListSection(title: String, apps: JB, footer: String) {
    var picking by remember { mutableStateOf(false) }
    val list = apps.value.arr
    SectionCard(title, footer = footer) {
        if (list.isEmpty()) Secondary("None.")
        list.forEachIndexed { i, a ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                AppLabel(a.str ?: "", Modifier.weight(1f))
                RemoveButton { apps.set(JsonArray(list.filterIndexed { j, _ -> j != i })) }
            }
        }
        TextButton({ picking = true }) {
            Icon(Icons.Outlined.Add, null)
            Spacer(Modifier.width(6.dp))
            Text("App")
        }
    }
    if (picking) {
        AppPickerDialog({ picking = false }, taken = list.mapNotNull { it.str }.toSet()) { ids ->
            apps.set(JsonArray(list + ids.filter { id -> list.none { it.str == id } }.map { JsonPrimitive(it) }))
            picking = false
        }
    }
}
