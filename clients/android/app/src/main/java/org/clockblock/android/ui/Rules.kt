// Rules: the list and one editor per kind of rule (as CCRules.swift).

package org.clockblock.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.CenterFocusStrong
import androidx.compose.material.icons.automirrored.outlined.HelpOutline
import androidx.compose.material.icons.outlined.Eco
import androidx.compose.material.icons.outlined.HourglassTop
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.automirrored.outlined.Rule
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material.icons.outlined.VerifiedUser
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import org.clockblock.android.JB
import org.clockblock.android.arr
import org.clockblock.android.bool
import org.clockblock.android.dateText
import org.clockblock.android.get
import org.clockblock.android.humanDuration
import org.clockblock.android.isNull
import org.clockblock.android.jobj
import org.clockblock.android.levelText
import org.clockblock.android.long
import org.clockblock.android.parseDuration
import org.clockblock.android.str
import org.clockblock.android.videosOf
import org.clockblock.android.with

data class RuleType(val type: String, val title: String, val icon: ImageVector, val help: String)

val ruleTypes = listOf(
    RuleType("budget", "Budget", Icons.Outlined.HourglassTop, "Time allowed per day or week"),
    RuleType("schedule", "Schedule", Icons.Outlined.CalendarMonth, "Limit at set times"),
    RuleType("focus", "Focus", Icons.Outlined.CenterFocusStrong, "Only what you allow, at set times"),
    RuleType("exception", "Exception", Icons.Outlined.VerifiedUser, "Lift other rules for some things"),
    RuleType("earning", "Earned time", Icons.Outlined.Eco, "Useful time gives time on a budget"),
)

/** Names new rules get before they have a target (see `ControlCenter.addRule`). */
val placeholderNames = ruleTypes.map { "New ${it.type}" }.toSet()

fun ruleTitle(type: String) = ruleTypes.firstOrNull { it.type == type }?.title ?: type.replaceFirstChar { it.uppercase() }

fun ruleIcon(type: String?) = ruleTypes.firstOrNull { it.type == type }?.icon ?: Icons.AutoMirrored.Outlined.HelpOutline

@Composable
fun NewRuleButton(m: ControlCenter) {
    var open by remember { mutableStateOf(false) }
    Box {
        ExtendedFloatingActionButton(onClick = { open = true }, icon = { Icon(Icons.Outlined.Add, null) }, text = { Text("New rule") })
        DropdownMenu(open, { open = false }) {
            ruleTypes.forEach { t ->
                DropdownMenuItem(
                    text = {
                        Column {
                            Text(t.title)
                            Secondary(t.help)
                        }
                    },
                    leadingIcon = { Icon(t.icon, null) },
                    onClick = {
                        open = false
                        m.addRule(t.type)
                    },
                )
            }
        }
    }
}

@Composable
fun RulesScreen(m: ControlCenter) {
    val ids = m.ruleIds
    if (ids.isEmpty()) {
        Column(Modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Icon(Icons.AutoMirrored.Outlined.Rule, null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.size(12.dp))
            Text("No rules yet.", style = MaterialTheme.typography.titleMedium)
            Secondary("Add a budget, a schedule or a focus time. When rules disagree, the strictest wins; exceptions lift the rules they name.")
        }
        return
    }
    LazyColumn(
        contentPadding = PaddingValues(16.dp, 16.dp, 16.dp, 96.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        items(ids, key = { it }) { id -> RuleRow(m, id) }
        item { Secondary("When rules disagree, the strictest wins; exceptions lift the rules they name.") }
    }
}

@Composable
private fun RuleRow(m: ControlCenter, id: String) {
    val r = m.rule(id)
    val spec = r["spec"]
    val enabled = r["enabled"].bool ?: true
    val b = JB({ m.rule(id) }, { m.ruleBinding(id).set(it) })
    Card(
        Modifier.fillMaxWidth().clickable { m.open(Page.Rule(id)) },
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
    ) {
        Row(Modifier.padding(14.dp).alpha(if (enabled) 1f else 0.6f), verticalAlignment = Alignment.CenterVertically) {
            Icon(ruleIcon(r["type"].str), null, tint = if (enabled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline)
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(m.ruleName(id), fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Secondary(ruleSummary(m, r))
                m.budget(id)?.let { bs ->
                    val (used, limit) = budgetUse(bs)
                    ShareBar(used.toDouble() / limit, modifier = Modifier.padding(top = 4.dp))
                }
            }
            if ((spec["targets"].arr + spec["allow_only"].arr).isEmpty() && r["type"].str != "focus" && spec["results"].isNull) {
                Icon(Icons.Outlined.Warning, "No target yet", tint = Orange)
            }
            if (m.pending("rule", id) != null) Icon(Icons.Outlined.HourglassTop, "A change is waiting", tint = Orange)
            Switch(enabled, { b.setFlag("enabled", it) }, Modifier.padding(start = 8.dp))
        }
    }
}

private fun ruleSummary(m: ControlCenter, r: JsonElement): String {
    val spec = r["spec"]
    val targets = (spec["targets"].arr + spec["allow_only"].arr).map { m.targetLabel(it) }
    val what = if (targets.isEmpty()) "nothing yet" else targets.joinToString(", ")
    return when (r["type"].str) {
        "budget" -> {
            val limit = spec["limit"].str ?: ""
            val amount = if (videosOf(limit) != null) limit else humanDuration(parseDuration(limit) ?: 0)
            val per = when (spec["window"].str) {
                "hour" -> "an hour"
                "week" -> "a week"
                "visit" -> "each time you open it"
                else -> "a day"
            }
            "$amount $per · $what"
        }
        "schedule" -> "${levelText(if (spec["level"].isNull) JsonPrimitive("block") else spec["level"])} at set times · $what"
        "focus" -> "only $what"
        "exception" -> "lifts rules for $what"
        "earning" -> {
            fun d(k: String) = humanDuration(parseDuration(spec[k].str ?: "") ?: 0)
            val gives = "give ${d("gives")} on ${m.budgetName(spec["budget"].str)}"
            val source = spec["results"]["source"].str
            if (source != null) {
                "${spec["every"].long ?: 0} ${spec["results"]["unit"].str ?: "results"} $gives · $source"
            } else {
                "${d("every")} $gives · $what"
            }
        }
        else -> what
    }
}

@Composable
fun RuleEditor(m: ControlCenter, id: String) {
    if (id !in m.ruleIds) return
    val rule = m.ruleBinding(id)
    val type = rule.value["type"].str ?: ""
    var confirmDelete by remember { mutableStateOf(false) }
    Column(
        Modifier.verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        m.pending("rule", id)?.let { p -> WaitingCallout(m, p) }
        SectionCard {
            OutlinedTextField(
                rule.text("name"), { rule.setText("name", it) }, Modifier.fillMaxWidth(),
                label = { Text("Name") }, singleLine = true,
            )
            SwitchRow("Enabled", rule.flag("enabled", true)) { rule.setFlag("enabled", it) }
            LabeledRow("Kind") {
                Icon(ruleIcon(type), null, tint = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.width(6.dp))
                Text(ruleTitle(type))
            }
            LabeledRow("Id") { Secondary(id) }
        }
        // A new rule is named after its first target while it still has
        // its placeholder name ("New schedule" → "Schedule: Chrome").
        val spec = rule.field("spec").let { raw ->
            JB({ raw.value }, { new ->
                val before = raw.value["targets"].arr + raw.value["allow_only"].arr
                raw.set(new)
                val first = (new["targets"].arr + new["allow_only"].arr).firstOrNull()
                if (before.isEmpty() && first != null && rule.text("name") in placeholderNames) {
                    rule.setText("name", "${ruleTitle(type)}: ${m.targetLabel(first)}")
                }
            })
        }
        when (type) {
            "budget" -> BudgetFields(m, id, spec)
            "schedule" -> {
                TargetsEditor(m, "Applies to", spec.field("targets"))
                TimeRangesEditor("When", spec.field("when"), required = true)
                SectionCard { LevelPicker("During these times", spec.field("level")) }
            }
            "focus" -> {
                TargetsEditor(
                    m, "Allowed during focus", spec.field("allow_only"),
                    footer = "Everything else gets the level below. Essential apps (phone, settings, launcher, keyboard, clockblock) always work.",
                )
                TimeRangesEditor("When", spec.field("when"), required = true)
                SectionCard { LevelPicker("Everything else", spec.field("level")) }
            }
            "exception" -> ExceptionFields(m, id, spec)
            "earning" -> EarningFields(m, spec)
            else -> SectionCard { Text("This kind of rule can only be edited in the rules file.") }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton({ m.moveRule(id, -1) }) { Icon(Icons.Outlined.KeyboardArrowUp, null); Text("Up") }
            OutlinedButton({ m.moveRule(id, 1) }) { Icon(Icons.Outlined.KeyboardArrowDown, null); Text("Down") }
            Spacer(Modifier.weight(1f))
            TextButton({ confirmDelete = true }) { Text("Delete rule…", color = MaterialTheme.colorScheme.error) }
        }
    }
    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Delete “${m.ruleName(id)}”?") },
            text = {
                Text(
                    if (type == "exception" || type == "earning") {
                        "Allowing less is a stricter change: it applies at once, unless you made those wait too."
                    } else {
                        "Removing a limit is a looser change: it waits before applying."
                    },
                )
            },
            confirmButton = {
                TextButton({
                    confirmDelete = false
                    m.deleteRule(id)
                }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton({ confirmDelete = false }) { Text("Cancel") } },
        )
    }
}

@Composable
fun WaitingCallout(m: ControlCenter, p: JsonElement) {
    Callout(
        Icons.Outlined.HourglassTop, Orange,
        "Waiting: ${m.describeChange(p)}. Applies ${dateText(p["effective_ms"].long ?: 0)}; until then the previous version is enforced.",
        if (m.devOn) "Apply now" else "Withdraw",
    ) { if (m.devOn) m.applyPending(p["id"].long ?: 0) else m.cancelPending(p["id"].long ?: 0) }
}

@Composable
private fun BudgetFields(m: ControlCenter, id: String, spec: JB) {
    val videos = videosOf(spec.text("limit"))
    TargetsEditor(
        m, if (videos == null) "Counts time on" else "Counts videos on", spec.field("targets"),
        footer = if (videos == null) {
            "Time on any of these, on any device, adds up."
        } else {
            "Counts YouTube Shorts in the app, with “parts of apps” on. In a browser with the extension: YouTube, Reels, TikTok and " +
                "Facebook videos. Others aren't noticed. The last video allowed can be watched to its end."
        },
    )
    SectionCard("Limit") {
        Segmented(if (videos == null) "time" else "videos", listOf("time" to "Time", "videos" to "Number of videos")) {
            when {
                it == "time" && videos != null -> spec.set(spec.value.with("limit", JsonPrimitive("1h")).with("window", JsonPrimitive("day")))
                // Its steps may count minutes.
                it == "videos" && videos == null -> spec.set(
                    spec.value.with("limit", JsonPrimitive("10 videos")).with("levels", JsonPrimitive(spec.value["levels"].str ?: "default")),
                )
            }
        }
        if (videos == null) {
            DurationField("Allowed", spec.seconds("limit", 3600), { spec.setSeconds("limit", it) })
        } else {
            fun set(n: Long) = spec.setText("limit", if (n <= 1) "1 video" else "$n videos")
            LabeledRow("Allowed") {
                IconButton({ set(videos - 1) }) { Icon(Icons.Outlined.Remove, "Less") }
                Text(if (videos == 1L) "1 video" else "$videos videos")
                IconButton({ set(videos + 1) }) { Icon(Icons.Outlined.Add, "More") }
            }
        }
        val windows = listOf("hour" to "Hour", "day" to "Day", "week" to "Week") +
            if (videos == null) emptyList() else listOf("visit" to "Visit")
        Secondary("Each")
        Segmented(spec.text("window", "day"), windows) {
            // An hour an hour limits nothing.
            val less = it == "hour" && videos == null && spec.seconds("limit", 3600) >= 3600
            spec.set(spec.value.with("window", JsonPrimitive(it)).let { s -> if (less) s.with("limit", JsonPrimitive("10m")) else s })
        }
        if (spec.text("window", "day") == "visit") {
            Secondary("Starts over each time you open it. Going on to a video too many closes it for five minutes.")
        }
        val levels = spec.value["levels"]
        val pause = pauseOf(levels)
        if (levels.str != null || pause != null) {
            val p = if (pause != null) "default" else levels.str ?: "default"
            Choice(
                if (videos == null) "When time runs out" else "After the last video", if (videos != null && p == "strict") "default" else p,
                listOfNotNull(
                    "gentle" to "Gentle: warnings only",
                    if (videos == null) "default" to "Default: warn, pause, then block" else "default" to "Default: block the next one",
                    if (videos == null) "strict" to "Strict: block at the limit" else null,
                ),
            ) { if (it != p) spec.setText("levels", it) }
            if (videos == null) {
                Secondary(
                    when (p) {
                        "gentle" -> "A warning at 80 % and at 100 %, nothing is blocked."
                        "strict" -> "A warning at 80 %, blocked at 100 %."
                        else -> "A warning at 80 %, a pause at 100 %, blocked after one more minute."
                    },
                )
                if (pause != null) PausePicker(pause) { spec.set(spec.value.with("levels", levelsWith(it))) }
            }
        } else {
            LabeledRow("When time runs out") { Secondary("Custom steps (rules file)") }
        }
        m.budget(id)?.let { b ->
            LabeledRow("Used now") { Text(budgetText(b)) }
            usedElsewhere(b)?.let { LabeledRow("On other devices") { Text(it) } }
            b["earning"].arr.forEach { Secondary("${it["name"].str}: ${earningText(it)}") }
        }
    }
}

/** Useful time that gives time on a budget (ADR 0046). */
@Composable
private fun EarningFields(m: ControlCenter, spec: JB) {
    // Of an app connected to clockblock on a computer (ADR 0046).
    val results = spec.value["results"]
    if (results.isNull) {
        TargetsEditor(m, "Time spent on", spec.field("targets"), footer = "Time on any of these, on any device, adds up.")
    }
    SectionCard(
        "Gives time",
        footer = "It only raises that budget: schedules, focus and other budgets still hold. What is left over ends with the budget's " +
            "day or week, unless you keep it: then it stays for up to two weeks.",
    ) {
        val budget = spec.text("budget")
        if (m.budgetIds.isEmpty()) {
            Secondary("Add a budget first: earned time raises its limit.")
        } else {
            val choose = if (budget in m.budgetIds) emptyList() else listOf(budget to "Choose one")
            Choice("On the budget", budget, choose + m.budgetIds.map { it to m.ruleName(it) }) { spec.setText("budget", it) }
        }
        if (results.isNull) {
            DurationField("Every", spec.seconds("every", 600), { spec.setSeconds("every", it) })
        } else {
            val every = spec.value["every"].long ?: 20
            fun set(n: Long) = spec.set(spec.value.with("every", JsonPrimitive(maxOf(1, n))))
            LabeledRow("Every $every ${results["unit"].str ?: "results"} in ${results["source"].str}") {
                IconButton({ set((every - 1) / 5 * 5) }) { Icon(Icons.Outlined.Remove, "Less") }
                IconButton({ set((every / 5 + 1) * 5) }) { Icon(Icons.Outlined.Add, "More") }
            }
        }
        DurationField("Gives", spec.seconds("gives", 300), { spec.setSeconds("gives", it) })
        DurationField("At most", spec.seconds("at_most", 1800), { spec.setSeconds("at_most", it) })
        // Hours keep nothing (ADR 0053).
        val keeps = !spec.value["keep"].isNull
        if (keeps || m.rule(spec.text("budget"))["spec"]["window"].str != "hour") {
            SwitchRow("Keep what is left over", keeps) { spec.set(spec.value.with("keep", if (it) JsonPrimitive("1h") else null)) }
        }
        if (keeps) DurationField("Keep at most", spec.seconds("keep", 3600), { spec.setSeconds("keep", it) })
    }
}

@Composable
private fun ExceptionFields(m: ControlCenter, id: String, spec: JB) {
    TargetsEditor(m, "Lifts limits on", spec.field("targets"))
    TimeRangesEditor("When", spec.field("when"))
    val overrides = spec.value["overrides"].arr
    val chosen = overrides.mapNotNull { it["rule"].str }
    val mode = when {
        overrides.isEmpty() -> "all"
        overrides.size == 1 && overrides[0].str != null -> overrides[0].str!!
        else -> "rules"
    }
    SectionCard("Which rules") {
        Choice(
            "Lifts", mode,
            listOf("all" to "Every rule", "budget" to "Budgets", "schedule" to "Schedules", "focus" to "Focus", "rules" to "Chosen rules"),
        ) { v ->
            when (v) {
                "all" -> spec.set(spec.value.with("overrides", JsonNull))
                "rules" -> m.ruleIds.firstOrNull { it != id }?.let {
                    spec.set(spec.value.with("overrides", JsonArray(listOf(jobj("rule" to it)))))
                }
                else -> spec.set(spec.value.with("overrides", JsonArray(listOf(JsonPrimitive(v)))))
            }
        }
        if (mode == "rules") {
            m.ruleIds.filter { it != id }.forEach { rid ->
                SwitchRow(m.ruleName(rid), rid in chosen) { on ->
                    val c = if (on) chosen + rid else chosen - rid
                    if (c.isNotEmpty()) { // none would mean every rule
                        spec.set(spec.value.with("overrides", JsonArray(c.map { jobj("rule" to it) })))
                    }
                }
            }
        }
        Choice("Instead", spec.text("level", "allow"), listOf("allow" to "Allow", "warn" to "Only warn")) {
            spec.setText("level", it)
        }
    }
}
