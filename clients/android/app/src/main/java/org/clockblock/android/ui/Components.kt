// Building blocks shared by the screens and editors.

@file:OptIn(ExperimentalMaterial3Api::class)

package org.clockblock.android.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Apps
import androidx.compose.material.icons.outlined.Category
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.RemoveCircleOutline
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import org.clockblock.android.AppCatalog
import org.clockblock.android.CoreFailure
import org.clockblock.android.JB
import org.clockblock.android.Level
import org.clockblock.android.arr
import org.clockblock.android.durationText
import org.clockblock.android.get
import org.clockblock.android.humanDuration
import org.clockblock.android.int
import org.clockblock.android.isNull
import org.clockblock.android.jobj
import org.clockblock.android.levelOf
import org.clockblock.android.normalizeSite
import org.clockblock.android.parseDuration
import org.clockblock.android.str
import org.clockblock.android.with

// MARK: layout

@Composable
fun SectionCard(
    title: String? = null,
    icon: ImageVector? = null,
    footer: String? = null,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(modifier.fillMaxWidth()) {
        if (title != null) {
            Row(Modifier.padding(start = 4.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                if (icon != null) {
                    Icon(icon, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.primary)
                    Spacer(Modifier.width(6.dp))
                }
                Text(title, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
            }
        }
        Card(
            Modifier.fillMaxWidth(),
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
        ) {
            Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                content()
            }
        }
        if (footer != null) {
            Text(
                footer, Modifier.padding(start = 4.dp, top = 6.dp, end = 4.dp),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
fun Callout(
    icon: ImageVector,
    color: Color,
    text: String,
    action: String? = null,
    onAction: (() -> Unit)? = null,
) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(color.copy(alpha = 0.12f)).padding(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, null, tint = color)
        Spacer(Modifier.width(10.dp))
        Text(text, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        if (action != null && onAction != null) TextButton(onAction) { Text(action) }
    }
}

@Composable
fun Secondary(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
fun ShareBar(fraction: Double, color: Color = MaterialTheme.colorScheme.primary, modifier: Modifier = Modifier) {
    LinearProgressIndicator(
        progress = { fraction.coerceIn(0.0, 1.0).toFloat() },
        modifier = modifier.fillMaxWidth(),
        color = color,
        trackColor = MaterialTheme.colorScheme.surfaceVariant,
        drawStopIndicator = {},
    )
}

@Composable
fun LabeledRow(label: String, modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(modifier.fillMaxWidth().heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        content()
    }
}

@Composable
fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    LabeledRow(label) { Switch(checked, onChange) }
}

/** A labelled dropdown of (value, title) choices. */
@Composable
fun Choice(label: String, value: String, options: List<Pair<String, String>>, onChange: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(open, { open = it }) {
        OutlinedTextField(
            value = options.firstOrNull { it.first == value }?.second ?: value,
            onValueChange = {},
            readOnly = true,
            label = { Text(label) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.fillMaxWidth().menuAnchor(MenuAnchorType.PrimaryNotEditable),
        )
        ExposedDropdownMenu(open, { open = false }) {
            options.forEach { (v, t) ->
                DropdownMenuItem(text = { Text(t) }, onClick = {
                    onChange(v)
                    open = false
                })
            }
        }
    }
}

@Composable
fun Segmented(value: String, options: List<Pair<String, String>>, onChange: (String) -> Unit) {
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        options.forEachIndexed { i, (v, t) ->
            SegmentedButton(
                selected = v == value,
                onClick = { onChange(v) },
                shape = SegmentedButtonDefaults.itemShape(i, options.size),
            ) { Text(t, maxLines = 1) }
        }
    }
}

@Composable
fun RemoveButton(onClick: () -> Unit) {
    IconButton(onClick) {
        Icon(Icons.Outlined.RemoveCircleOutline, "Remove", tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

// MARK: apps and targets

@Composable
fun AppIcon(id: String, size: Int = 28) {
    val icon = remember(id) { AppCatalog.icon(id) }
    if (icon != null) {
        Image(icon, null, Modifier.size(size.dp))
    } else {
        Icon(Icons.Outlined.Apps, null, Modifier.size(size.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun AppLabel(id: String, modifier: Modifier = Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        AppIcon(id, 24)
        Spacer(Modifier.width(10.dp))
        Text(remember(id, AppCatalog.told) { AppCatalog.name(id) }, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
fun TargetView(m: ControlCenter, target: JsonElement, modifier: Modifier = Modifier) {
    val c = target["category"].str
    val a = target["app"].str
    val d = target["domain"].str
    when {
        c != null -> IconLabel(Icons.Outlined.Category, m.categoryName(c), modifier)
        a != null -> AppLabel(a, modifier)
        d != null -> IconLabel(Icons.Outlined.Language, d, modifier)
        else -> Text("?", modifier)
    }
}

@Composable
fun IconLabel(icon: ImageVector, text: String, modifier: Modifier = Modifier, tint: Color = MaterialTheme.colorScheme.primary) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, Modifier.size(24.dp), tint = tint)
        Spacer(Modifier.width(10.dp))
        Text(text, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** A list of `{category}`, `{app}` or `{domain}` targets with add buttons. */
@Composable
fun TargetsEditor(m: ControlCenter, title: String, targets: JB, footer: String? = null) {
    var pickingApp by remember { mutableStateOf(false) }
    var addingSite by remember { mutableStateOf(false) }
    var pickingCategory by remember { mutableStateOf(false) }
    var offer by remember { mutableStateOf<Pair<List<JsonElement>, List<JsonElement>>?>(null) }
    val scope = rememberCoroutineScope()
    val list = targets.value.arr
    fun add(t: JsonElement) {
        val cur = targets.value.arr
        if (t !in cur) targets.set(JsonArray(cur + t))
    }

    /** Adds apps or a site, unless premade categories contain one: then asks. */
    fun addSuggesting(ts: List<JsonElement>) {
        if (ts.isEmpty()) return
        scope.launch {
            val named = targets.value.arr.mapNotNull { it["category"].str }.toSet()
            val fresh = m.suggest(ts).filter { tpl ->
                m.categoryFromTemplate(tpl["preset"].str ?: "")?.let { it !in named } ?: true
            }
            if (fresh.isEmpty()) ts.forEach { add(it) } else offer = ts to fresh
        }
    }

    /** The template's category (copied now if needed), plus picked apps it does not cover. */
    fun use(tpl: JsonElement, picked: List<JsonElement> = emptyList()) {
        val pid = tpl["preset"].str ?: ""
        val cid = m.categoryFromTemplate(pid) ?: m.addCategory(tpl["name"].str ?: "", pid, open = false)
        add(jobj("category" to cid))
        val apps = tpl["matchers"].arr.filter { it["kind"].str == "app_id" }.mapNotNull { it["pattern"].str?.lowercase() }.toSet()
        picked.filter { it["domain"].str == null && it["app"].str?.lowercase() !in apps }.forEach { add(it) }
    }
    SectionCard(title, footer = footer) {
        if (list.isEmpty()) Secondary("Nothing yet: add a category, an app or a website.")
        list.forEachIndexed { i, t ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                TargetView(m, t, Modifier.weight(1f))
                RemoveButton { targets.set(JsonArray(list.filterIndexed { j, _ -> j != i })) }
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Box {
                AssistChip({ pickingCategory = true }, { Text("Category") }, leadingIcon = { Icon(Icons.Outlined.Add, null) })
                DropdownMenu(pickingCategory, { pickingCategory = false }) {
                    if (m.categoryIds.isEmpty()) DropdownMenuItem({ Text("No categories yet") }, {}, enabled = false)
                    m.categoryIds.forEach { id ->
                        DropdownMenuItem({ Text(m.categoryName(id)) }, {
                            add(jobj("category" to id))
                            pickingCategory = false
                        })
                    }
                }
            }
            AssistChip({ pickingApp = true }, { Text("App") }, leadingIcon = { Icon(Icons.Outlined.Add, null) })
            AssistChip({ addingSite = true }, { Text("Website") }, leadingIcon = { Icon(Icons.Outlined.Add, null) })
        }
    }
    if (pickingApp) {
        AppPickerDialog(
            { pickingApp = false },
            taken = list.mapNotNull { it["app"].str }.toSet(),
            note = { id -> m.categoriesListing(id).takeIf { it.isNotEmpty() }?.let { "In " + it.joinToString() } },
            templates = m.offeredTemplates,
            pickTemplate = {
                pickingApp = false
                use(it)
            },
        ) { ids ->
            pickingApp = false
            addSuggesting(ids.map { jobj("app" to it) })
        }
    }
    if (addingSite) {
        WebsiteDialog({ addingSite = false }) {
            addingSite = false
            addSuggesting(listOf(jobj("domain" to it)))
        }
    }
    offer?.let { (picked, templates) ->
        val first = templates[0]
        val matchers = picked.map { t ->
            t["app"].str?.let { jobj("kind" to "app_id", "pattern" to it) }
                ?: jobj("kind" to "domain", "pattern" to t["domain"].str)
        }
        AlertDialog(
            onDismissRequest = { offer = null },
            title = { Text("${first["name"].str} is a premade category") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        "${first["name"].str} also covers ${m.templateSummary(first, matchers)}. " +
                            "One category covers the app and the site everywhere.",
                    )
                    Spacer(Modifier.size(8.dp))
                    templates.take(3).forEach { tpl ->
                        val pid = tpl["preset"].str ?: ""
                        val existing = m.categoryFromTemplate(pid)
                        TextButton({
                            use(tpl, picked)
                            offer = null
                        }) {
                            Text(if (existing != null) "Use your “${m.categoryName(existing)}” category" else "Use “${tpl["name"].str}”")
                        }
                    }
                }
            },
            confirmButton = {},
            dismissButton = {
                TextButton({
                    picked.forEach { add(it) }
                    offer = null
                }) { Text(if (picked.size == 1) "Just ${m.targetLabel(picked[0])}" else "Just these ${picked.size} apps") }
            },
        )
    }
}

@Composable
fun AppPickerDialog(
    onDismiss: () -> Unit,
    taken: Set<String> = emptySet(),
    note: (String) -> String? = { null },
    templates: List<JsonElement> = emptyList(),
    pickTemplate: ((JsonElement) -> Unit)? = null,
    pick: (List<String>) -> Unit,
) {
    var query by remember { mutableStateOf("") }
    var selected by remember { mutableStateOf(listOf<String>()) }
    val all = remember { AppCatalog.installed() }
    val q = query.trim().lowercase()
    val apps = all.filter { q.isEmpty() || it.name.lowercase().contains(q) || it.id.lowercase().contains(q) }
    val typedId = q.takeIf { it.contains('.') && ' ' !in it && apps.none { a -> a.id.lowercase() == it } }
    // From two letters: one would list most of them.
    val shown = if (pickTemplate == null || q.length < 2) {
        emptyList()
    } else {
        templates.filter { (it["name"].str ?: "").lowercase().contains(q) || (it["group"].str ?: "").lowercase().contains(q) }.take(4)
    }
    fun toggle(id: String) {
        selected = if (id in selected) selected - id else selected + id
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Choose apps") },
        text = {
            Column {
                OutlinedTextField(
                    query, { query = it }, Modifier.fillMaxWidth(),
                    placeholder = { Text("Search apps or premade categories") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = {
                        when {
                            selected.isNotEmpty() -> pick(selected)
                            else -> apps.firstOrNull { it.id !in taken }?.let { pick(listOf(it.id)) }
                                ?: typedId?.let { pick(listOf(it)) }
                        }
                    }),
                )
                Spacer(Modifier.size(8.dp))
                LazyColumn(Modifier.heightIn(max = 380.dp)) {
                    if (shown.isNotEmpty()) {
                        item { Secondary("Premade categories", Modifier.padding(top = 4.dp)) }
                        items(shown, key = { "t-" + (it["preset"].str ?: "") }) { t ->
                            Row(
                                Modifier.fillMaxWidth().clickable { pickTemplate?.invoke(t) }.padding(vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Icon(Icons.Outlined.Category, null, tint = MaterialTheme.colorScheme.primary)
                                Spacer(Modifier.width(10.dp))
                                Column {
                                    Text(t["name"].str ?: "?")
                                    t["description"].str?.let { Secondary(it) }
                                }
                            }
                        }
                        item { Secondary("Apps", Modifier.padding(top = 8.dp)) }
                    }
                    typedId?.let { id -> item(key = "typed") { AppRow(id, id in selected, false, null) { toggle(id) } } }
                    items(apps, key = { it.id }) { app ->
                        val here = app.id in taken
                        AppRow(app.id, here || app.id in selected, here, if (here) "Already here" else note(app.id)) { toggle(app.id) }
                    }
                }
            }
        },
        confirmButton = {
            TextButton({ pick(selected) }, enabled = selected.isNotEmpty()) {
                Text(if (selected.size > 1) "Add ${selected.size} apps" else "Add")
            }
        },
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
    )
}

@Composable
private fun AppRow(id: String, checked: Boolean, disabled: Boolean, note: String?, toggle: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(enabled = !disabled, onClick = toggle).alpha(if (disabled) 0.5f else 1f),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked, { toggle() }, enabled = !disabled)
        Column(Modifier.weight(1f)) {
            AppLabel(id)
            note?.let { Secondary(it, Modifier.padding(start = 34.dp)) }
        }
    }
}

@Composable
fun WebsiteDialog(onDismiss: () -> Unit, add: (String) -> Unit) {
    var text by remember { mutableStateOf("") }
    val site = normalizeSite(text)
    val host = site.substringBefore('/')
    val ok = host.contains('.')
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Add a website") },
        text = {
            Column {
                OutlinedTextField(
                    text, { text = it }, Modifier.fillMaxWidth(), placeholder = { Text("youtube.com or instagram.com/direct") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { if (ok) add(site) }),
                )
                Spacer(Modifier.size(8.dp))
                Secondary(
                    when {
                        !ok -> "Type a site, like youtube.com, or a part of one, like youtube.com/shorts."
                        site == host -> "Covers $host and its subdomains. Websites are limited by the desktop browser extension; on Android they are not enforced yet."
                        else -> "Covers ${site.removePrefix(host)} and below, on $host and its subdomains. The desktop browser extension tells parts of sites apart."
                    },
                )
            }
        },
        confirmButton = { TextButton({ add(site) }, enabled = ok) { Text("Add") } },
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
    )
}

// MARK: durations

/** A duration in seconds: a text field ("1h30m") and −/+ 5 minutes. */
@Composable
fun DurationField(label: String, seconds: Long, onChange: (Long) -> Unit, step: Long = 300) {
    // Typing changes `seconds` too; rewriting the text then would turn "1"
    // into "1s" before "10m" is finished. Only follow changes from elsewhere.
    var text by remember { mutableStateOf(durationText(seconds)) }
    var typed by remember { mutableLongStateOf(seconds) }
    if (seconds != typed) {
        typed = seconds
        text = durationText(seconds)
    }
    val parsed = parseDuration(text)
    LabeledRow(label) {
        IconButton({ onChange(maxOf(0, seconds - step)) }) { Icon(Icons.Outlined.Remove, "Less") }
        OutlinedTextField(
            text,
            {
                text = it
                parseDuration(it)?.let { secs ->
                    typed = secs
                    onChange(secs)
                }
            },
            Modifier.width(110.dp),
            singleLine = true,
            isError = parsed == null,
            supportingText = { Text(humanDuration(parsed ?: seconds), maxLines = 1) },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Done),
        )
        IconButton({ onChange(seconds + step) }) { Icon(Icons.Outlined.Add, "More") }
    }
}

// MARK: time ranges

@Composable
/**
 * Weekly time ranges. `required`: schedules and focus need at least one (the
 * core refuses none), so the last one can't be removed; "always" is a range
 * from a time to the same time, every day.
 */
fun TimeRangesEditor(title: String, ranges: JB, emptyMeans: String = "Always", required: Boolean = false) {
    val list = ranges.value.arr
    SectionCard(title, footer = if (required) "Same start and end means the whole day." else null) {
        if (list.isEmpty()) Secondary(if (required) "Add a time range: when this rule applies." else emptyMeans)
        list.forEachIndexed { i, _ ->
            val removable = !required || list.size > 1
            TimeRangeRow(ranges.index(i), if (!removable) null else ({
                val rest = list.filterIndexed { j, _ -> j != i }
                ranges.set(if (rest.isEmpty()) JsonNull else JsonArray(rest))
            }))
            if (i < list.lastIndex) HorizontalDivider()
        }
        TextButton({
            val r = jobj("days" to listOf("mon", "tue", "wed", "thu", "fri"), "start" to "09:00", "end" to "17:00")
            ranges.set(JsonArray(list + r))
        }) {
            Icon(Icons.Outlined.Add, null)
            Spacer(Modifier.width(6.dp))
            Text("Add time range")
        }
    }
}

@Composable
fun TimeRangeRow(range: JB, remove: (() -> Unit)?) {
    val days = range.value["days"].arr.mapNotNull { it.str }
    fun isOn(d: String) = days.isEmpty() || d in days
    fun toggle(d: String) {
        val set = (if (days.isEmpty()) weekdays else days).toMutableSet()
        if (!set.add(d)) set.remove(d)
        val ordered = weekdays.filter { it in set }
        // Every day is written as no list; no day at all is not allowed.
        when {
            ordered.size == 7 -> range.set(range.value.with("days", null))
            ordered.isNotEmpty() -> range.set(range.value.with("days", JsonArray(ordered.map { JsonPrimitive(it) })))
        }
    }
    val start = range.value["start"].str ?: "09:00"
    val end = range.value["end"].str ?: "17:00"
    var editing by remember { mutableStateOf<String?>(null) }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
            weekdays.forEachIndexed { i, d ->
                val on = isOn(d)
                Box(
                    Modifier.size(34.dp).clip(CircleShape)
                        .background(if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceVariant)
                        .clickable { toggle(d) },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        listOf("M", "T", "W", "T", "F", "S", "S")[i],
                        color = if (on) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
            Spacer(Modifier.weight(1f))
            if (remove != null) RemoveButton(remove)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            TextButton({ editing = "start" }) { Text(start, style = MaterialTheme.typography.titleMedium) }
            Text("to")
            TextButton({ editing = "end" }) { Text(end, style = MaterialTheme.typography.titleMedium) }
            Spacer(Modifier.weight(1f))
            if (start != end) {
                TextButton({ range.set(range.value.with("start", JsonPrimitive("00:00")).with("end", JsonPrimitive("00:00"))) }) {
                    Text("All day")
                }
            }
        }
        Secondary(describeRange(days, start, end))
    }
    editing?.let { key ->
        TimeDialog(if (key == "start") start else end, { editing = null }) { v ->
            range.set(range.value.with(key, JsonPrimitive(v)))
            editing = null
        }
    }
}

private fun describeRange(days: List<String>, start: String, end: String): String {
    val whenText = when {
        days.isEmpty() -> "Every day"
        days == listOf("mon", "tue", "wed", "thu", "fri") -> "Weekdays"
        days == listOf("sat", "sun") -> "Weekends"
        else -> days.joinToString(", ") { it.replaceFirstChar { c -> c.uppercase() } }
    }
    if (start == end) return "$whenText, all day"
    return if (end < start) "$whenText, $start to $end the next day" else "$whenText, $start to $end"
}

/** Picks "HH:MM". */
@Composable
fun TimeDialog(value: String, onDismiss: () -> Unit, onPick: (String) -> Unit) {
    val parts = value.split(":").mapNotNull { it.toIntOrNull() }
    val state = rememberTimePickerState(parts.getOrElse(0) { 0 }, parts.getOrElse(1) { 0 }, is24Hour = true)
    AlertDialog(
        onDismissRequest = onDismiss,
        text = { TimePicker(state) },
        confirmButton = { TextButton({ onPick("%02d:%02d".format(state.hour, state.minute)) }) { Text("OK") } },
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
    )
}

// MARK: levels

/** Warn / pause / block, as rule specs write them. */
@Composable
fun LevelPicker(title: String, level: JB) {
    val v = when (levelOf(if (level.value.isNull) JsonPrimitive("block") else level.value)) {
        is Level.Friction -> "pause"
        Level.Warn -> "warn"
        else -> "block"
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Choice(title, v, listOf("warn" to "Warn me", "pause" to "Pause first", "block" to "Block")) {
            if (it != v) level.set(if (it == "pause") jobj("friction" to aMinute) else JsonPrimitive(it))
        }
        if (v == "pause") PausePicker(level.value["friction"]) { level.set(jobj("friction" to it)) }
    }
}

@Composable
fun levelColor(l: JsonElement): Color = when (levelOf(l)) {
    is Level.Friction -> Orange
    Level.Block -> Red
    Level.Warn -> Color(0xFFF9A825)
    Level.Allow -> MaterialTheme.colorScheme.onSurfaceVariant
}

// MARK: bypass

/** Asks why and for how long; `start` runs `bypass.start` with the params. */
/** Harmless apps to suggest for a test, the first one installed. */
private val testApps = listOf(
    "com.android.calculator2", "com.google.android.calculator",
    "com.sec.android.app.popupcalculator", "com.miui.calculator",
)

/**
 * Test blocking (ADR 0034): limits a few apps for a few minutes without a
 * rule. Websites are not enforced on Android yet (ADR 0031).
 */
@Composable
fun TestDialog(onDismiss: () -> Unit, maxMinutes: Long = 10, start: suspend (JsonElement) -> Unit) {
    val suggested = remember {
        val installed = AppCatalog.installed().map { it.id }.toSet()
        testApps.firstOrNull { it in installed }
    }
    var apps by remember { mutableStateOf(listOfNotNull(suggested)) }
    var level by remember { mutableStateOf("block") }
    var minutes by remember { mutableStateOf(2L) }
    var picking by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Test blocking") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "Limits a few apps for a few minutes without writing a rule, so you can see enforcement " +
                        "work. It only adds limits, ends on its own, and the emergency bypass lifts it.",
                )
                apps.forEach { id ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        AppLabel(id, Modifier.weight(1f))
                        RemoveButton { apps = apps - id }
                    }
                }
                TextButton({ picking = true }) {
                    Icon(Icons.Outlined.Add, null)
                    Spacer(Modifier.width(6.dp))
                    Text("App…")
                }
                Segmented(level, listOf("block" to "Block", "pause" to "Pause", "warn" to "Warn")) { level = it }
                Text(
                    when (level) {
                        "pause" -> "A 10 s pause before the app opens."
                        "warn" -> "A notification when the app opens."
                        else -> "The block screen instead of the app."
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                // Longer in dev mode (ADR 0036): bigger steps past 10 min and an hour.
                val step = when {
                    minutes < 10 -> 1L
                    minutes < 60 -> 5L
                    else -> 30L
                }
                LabeledRow("For ${humanDuration(minutes * 60)}") {
                    IconButton({ minutes = maxOf(1, minutes - (if (minutes <= 10) 1 else if (minutes <= 60) 5 else 30)) }) {
                        Icon(Icons.Outlined.Remove, "Less")
                    }
                    IconButton({ minutes = minOf(maxMinutes, minutes + step) }) { Icon(Icons.Outlined.Add, "More") }
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(
                {
                    busy = true
                    scope.launch {
                        try {
                            val lvl: Any = when (level) {
                                "pause" -> jobj("friction" to jobj("kind" to "delay", "ms" to 10_000))
                                else -> level
                            }
                            start(
                                jobj(
                                    "targets" to apps.map { jobj("kind" to "app", "platform_id" to it) },
                                    "level" to lvl,
                                    "duration" to "${minutes}m",
                                ),
                            )
                        } catch (e: CoreFailure) {
                            error = e.message
                        } finally {
                            busy = false
                        }
                    }
                },
                enabled = apps.isNotEmpty() && !busy,
            ) { Text("Start test") }
        },
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
    )
    if (picking) {
        AppPickerDialog(onDismiss = { picking = false }, taken = apps.toSet()) { ids ->
            apps = apps + ids.filter { it !in apps }
            picking = false
        }
    }
}

@Composable
fun BypassDialog(
    scopeText: String,
    targets: List<JsonElement>?,
    onDismiss: () -> Unit,
    onStarted: () -> Unit,
    start: suspend (JsonElement) -> Unit,
    settings: suspend () -> JsonElement,
) {
    var reason by remember { mutableStateOf("") }
    var minutes by remember { mutableStateOf(15L) }
    var minLen by remember { mutableStateOf(10) }
    var maxMin by remember { mutableStateOf(60L) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) {
        val b = try {
            settings()
        } catch (_: Exception) {
            JsonNull
        }
        minLen = b["min_reason_len"].int ?: 10
        maxMin = maxOf(5, (parseDuration(b["max_duration"].str ?: "1h") ?: 3600) / 60)
        minutes = maxOf(5, (parseDuration(b["default_duration"].str ?: "15m") ?: 900) / 60).coerceAtMost(maxMin)
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Emergency bypass") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(scopeText)
                OutlinedTextField(
                    reason, { reason = it }, Modifier.fillMaxWidth(), label = { Text("Why do you need it?") },
                    minLines = 2, maxLines = 4,
                    supportingText = { if (reason.length < minLen) Text("At least $minLen characters.") },
                )
                LabeledRow("For $minutes min") {
                    IconButton({ minutes = maxOf(5, minutes - 5) }) { Icon(Icons.Outlined.Remove, "Less") }
                    IconButton({ minutes = minOf(maxMin, minutes + 5) }) { Icon(Icons.Outlined.Add, "More") }
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(
                {
                    busy = true
                    scope.launch {
                        try {
                            start(jobj("reason" to reason, "duration" to "${minutes}m", "targets" to targets))
                            onStarted()
                        } catch (e: CoreFailure) {
                            error = e.message
                        } finally {
                            busy = false
                        }
                    }
                },
                enabled = reason.length >= minLen && !busy,
            ) { Text("Start bypass") }
        },
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
    )
}
