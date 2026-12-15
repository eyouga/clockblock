// Categories: groups of apps and sites, from scratch or copied from a premade
// one, which can include other categories and leave things out (ADR 0035).

package org.clockblock.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Category
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.HourglassTop
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.ViewWeek
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import org.clockblock.android.JB
import org.clockblock.android.arr
import org.clockblock.android.get
import org.clockblock.android.jobj
import org.clockblock.android.str
import org.clockblock.android.with

@Composable
fun CategoriesScreen(m: ControlCenter) {
    var creating by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxSize()) {
        LazyColumn(
            contentPadding = PaddingValues(16.dp, 16.dp, 16.dp, 96.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            item { Secondary("Categories group apps and websites, so one rule covers them all.") }
            items(m.categoryIds, key = { it }) { id ->
                Card(
                    Modifier.fillMaxWidth().clickable { m.open(Page.Category(id)) },
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
                ) {
                    Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Outlined.Category, null, tint = MaterialTheme.colorScheme.primary)
                        Spacer(Modifier.width(14.dp))
                        Column(Modifier.weight(1f)) {
                            Text(m.categoryName(id), fontWeight = FontWeight.Medium)
                            Secondary(categoryCaption(m, id))
                        }
                        if (m.pending("category", id) != null) Icon(Icons.Outlined.HourglassTop, null, tint = Orange)
                    }
                }
            }
        }
        ExtendedFloatingActionButton(
            onClick = { creating = true }, modifier = Modifier.align(Alignment.BottomEnd).padding(16.dp),
            icon = { Icon(Icons.Outlined.Add, null) }, text = { Text("New category") },
        )
    }
    if (creating) NewCategoryDialog(m) { creating = false }
}

/** "3 apps and sites, includes Instagram". */
fun categoryCaption(m: ControlCenter, id: String): String {
    val c = m.category(id)
    val n = c["matchers"].arr.size
    val inc = c["includes"].arr.mapNotNull { it.str }.map { m.categoryName(it) }
    return "$n app${if (n == 1) "" else "s"} and sites" + if (inc.isEmpty()) "" else ", includes ${inc.joinToString()}"
}

/** Premade categories, grouped by topic and service. */
@Composable
fun TemplatePickerDialog(
    m: ControlCenter,
    title: String,
    onDismiss: () -> Unit,
    none: String? = null,
    pick: (JsonElement?) -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            LazyColumn(Modifier.heightIn(max = 460.dp)) {
                if (none != null) {
                    item { TextButton({ pick(null) }) { Text(none) } }
                }
                m.templateGroups.forEach { (group, list) ->
                    item(key = "h-$group") {
                        Text(
                            group,
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.padding(top = 12.dp, bottom = 2.dp),
                        )
                    }
                    items(list, key = { it["preset"].str ?: "" }) { t ->
                        Column(Modifier.fillMaxWidth().clickable { pick(t) }.padding(vertical = 8.dp)) {
                            Text(t["name"].str ?: "?")
                            t["description"].str?.let { Secondary(it) }
                        }
                    }
                }
            }
        },
        confirmButton = {},
        dismissButton = { TextButton(onDismiss) { Text("Cancel") } },
    )
}

@Composable
private fun NewCategoryDialog(m: ControlCenter, dismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var template by remember { mutableStateOf<JsonElement?>(null) }
    var picking by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text("New category") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Secondary("Start from")
                OutlinedButton({ picking = true }, Modifier.fillMaxWidth()) {
                    Text(template?.get("name").str ?: "Nothing (pick apps yourself)")
                }
                template?.let { t ->
                    t["description"].str?.let { Text(it) }
                    Secondary("Copies ${m.templateSummary(t)}. You can change anything afterwards.")
                }
                OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), label = { Text("Name") }, singleLine = true)
            }
        },
        confirmButton = {
            TextButton({
                m.addCategory(name.trim(), template?.get("preset").str)
                dismiss()
            }, enabled = name.isNotBlank()) { Text("Create") }
        },
        dismissButton = { TextButton(dismiss) { Text("Cancel") } },
    )
    if (picking) {
        TemplatePickerDialog(m, "Start from", { picking = false }, none = "Nothing (pick apps yourself)") { t ->
            if (name.isEmpty() || m.presets.any { it["name"].str == name }) name = t?.get("name").str ?: ""
            template = t
            picking = false
        }
    }
}

@Composable
fun CategoryEditor(m: ControlCenter, id: String) {
    if (id !in m.categoryIds) return
    val category = m.categoryBinding(id)
    val c = category.value
    val users = m.rulesUsing(id)
    val includers = m.categoryIds.filter { JsonPrimitive(id) in m.category(it)["includes"].arr }
    var adding by remember { mutableStateOf<String?>(null) } // "matchers.app", "excludes.site"…
    var merging by remember { mutableStateOf(false) }
    var including by remember { mutableStateOf(false) }
    var offer by remember { mutableStateOf<JsonElement?>(null) }
    val scope = rememberCoroutineScope()

    fun add(key: String, matchers: List<JsonElement>, targets: List<JsonElement>) {
        val cur = category.value
        val list = cur[key].arr
        category.set(cur.with(key, JsonArray(list + matchers.filter { it !in list })))
        if (key != "matchers") return
        scope.launch {
            val have = m.category(id)["matchers"].arr
            // The whole service, not a section, and only if it adds something.
            offer = m.suggest(targets).firstOrNull { t ->
                t["excludes"].arr.isEmpty() && t["matchers"].arr.any { it !in have }
            }
        }
    }

    Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        m.pending("category", id)?.let { WaitingCallout(m, it) }
        SectionCard {
            OutlinedTextField(
                category.text("name"), { category.setText("name", it) }, Modifier.fillMaxWidth(),
                label = { Text("Name") }, placeholder = { Text(m.categoryName(id)) }, singleLine = true,
            )
            LabeledRow("Id") { Secondary(id) }
            m.template(c["template"].str)?.let { t -> LabeledRow("Copied from") { Secondary(t["name"].str ?: "?") } }
        }
        MatcherCard(
            category, "matchers", "Apps and websites", "Empty: add apps and websites, or include other categories.",
            "A website covers its subdomains: youtube.com includes m.youtube.com. With a path, only that part of the site: instagram.com/direct is Instagram's messages.",
        ) { adding = it }
        SectionCard("Includes", footer = "Everything in these categories is in this one too.") {
            val includes = c["includes"].arr.mapNotNull { it.str }
            if (includes.isEmpty()) Secondary("None.")
            includes.forEach { cid ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        IconLabel(Icons.Outlined.Category, m.categoryName(cid))
                        Secondary(categoryCaption(m, cid), Modifier.padding(start = 34.dp))
                    }
                    RemoveButton {
                        category.set(c.with("includes", JsonArray(c["includes"].arr.filter { it.str != cid })))
                    }
                }
            }
            Box {
                AssistChip({ including = true }, { Text("Include a category") }, leadingIcon = { Icon(Icons.Outlined.Add, null) })
                DropdownMenu(including, { including = false }) {
                    val options = m.includable(id)
                    if (options.isEmpty()) DropdownMenuItem({ Text("No other category") }, {}, enabled = false)
                    options.forEach { cid ->
                        DropdownMenuItem({ Text(m.categoryName(cid)) }, {
                            val cur = category.value
                            category.set(cur.with("includes", JsonArray(cur["includes"].arr + JsonPrimitive(cid))))
                            including = false
                        })
                    }
                }
            }
        }
        MatcherCard(
            category, "excludes", "Except", "Nothing left out.",
            "Left out even when an app, a website or an included category covers it. Parts of websites are told apart in the desktop browser; Android apps count as a whole.",
        ) { adding = it }
        SectionCard(footer = "Premade categories are copied: nothing here changes when they do.") {
            TextButton({ merging = true }) {
                Icon(Icons.Outlined.Download, null)
                Spacer(Modifier.width(8.dp))
                Text("Add apps and sites from a premade category")
            }
        }
        SectionCard("Used by") {
            if (users.isEmpty()) Secondary("No rule uses this category.")
            users.forEach { rid ->
                TextButton({ m.open(Page.Rule(rid)) }) {
                    Icon(ruleIcon(m.rule(rid)["type"].str), null)
                    Spacer(Modifier.width(8.dp))
                    Text(m.ruleName(rid))
                }
            }
            TextButton({ m.addRule("budget", jobj("category" to id)) }) { Text("Set a budget for this category…") }
        }
        val deletable = users.isEmpty() && includers.isEmpty()
        TextButton({ m.deleteCategory(id) }, enabled = deletable) {
            Text("Delete category", color = if (deletable) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outline)
        }
        if (users.isNotEmpty()) {
            Secondary("Remove it from the rules above first.")
        } else if (includers.isNotEmpty()) {
            Secondary("Included by ${includers.joinToString { m.categoryName(it) }}: remove it there first.")
        }
    }
    adding?.let { what ->
        val key = what.substringBefore('.')
        if (what.endsWith(".app")) {
            AppPickerDialog(
                { adding = null },
                taken = c[key].arr.filter { it["kind"].str == "app_id" }.mapNotNull { it["pattern"].str }.toSet(),
                note = { app ->
                    m.categoriesListing(app).filter { it != m.categoryName(id) }.takeIf { it.isNotEmpty() }
                        ?.let { "In " + it.joinToString() }
                },
                templates = m.offeredTemplates,
                pickTemplate = if (key == "matchers") {
                    { t ->
                        adding = null
                        m.merge(t, id)
                    }
                } else {
                    null
                },
            ) { apps ->
                adding = null
                add(key, apps.map { jobj("kind" to "app_id", "pattern" to it) }, apps.map { jobj("app" to it) })
            }
        } else {
            WebsiteDialog({ adding = null }) {
                adding = null
                add(key, listOf(jobj("kind" to "domain", "pattern" to it)), listOf(jobj("domain" to it)))
            }
        }
    }
    if (merging) {
        TemplatePickerDialog(m, "Add from a premade category", { merging = false }) { t ->
            t?.let { m.merge(it, id) }
            merging = false
        }
    }
    offer?.let { t ->
        AlertDialog(
            onDismissRequest = { offer = null },
            title = { Text("${t["name"].str} has more") },
            text = { Text("${t["name"].str} also uses ${m.templateSummary(t, m.category(id)["matchers"].arr)}. Add them too?") },
            confirmButton = {
                TextButton({
                    m.merge(t, id)
                    offer = null
                }) { Text("Add all of ${t["name"].str}") }
            },
            dismissButton = { TextButton({ offer = null }) { Text("Just this one") } },
        )
    }
}

/** A category's matchers or excludes, with add chips (`adding("matchers.app")`…). */
@Composable
private fun MatcherCard(category: JB, key: String, title: String, empty: String, footer: String, adding: (String) -> Unit) {
    val c = category.value
    val list = c[key].arr
    SectionCard(title, footer = footer) {
        if (list.isEmpty()) Secondary(empty)
        list.forEachIndexed { i, matcher ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                MatcherView(matcher, Modifier.weight(1f))
                RemoveButton { category.set(c.with(key, JsonArray(list.filterIndexed { j, _ -> j != i }))) }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            AssistChip({ adding("$key.app") }, { Text("App") }, leadingIcon = { Icon(Icons.Outlined.Add, null) })
            AssistChip({ adding("$key.site") }, { Text("Website") }, leadingIcon = { Icon(Icons.Outlined.Add, null) })
        }
    }
}

@Composable
private fun MatcherView(matcher: JsonElement, modifier: Modifier = Modifier) {
    val p = matcher["pattern"].str ?: ""
    when {
        matcher["kind"].str == "app_id" -> AppLabel(p, modifier)
        p.contains('/') -> IconLabel(Icons.Outlined.ViewWeek, p, modifier)
        else -> IconLabel(Icons.Outlined.Language, p, modifier)
    }
}
