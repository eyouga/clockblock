// Categories: groups of apps and sites, from a built-in list or by hand.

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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Category
import androidx.compose.material.icons.outlined.HourglassTop
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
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
                val c = m.category(id)
                val n = m.presetMatchers(c["preset"].str).size + c["matchers"].arr.size
                Card(
                    Modifier.fillMaxWidth().clickable { m.open(Page.Category(id)) },
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
                ) {
                    Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Outlined.Category, null, tint = MaterialTheme.colorScheme.primary)
                        Spacer(Modifier.width(14.dp))
                        Column(Modifier.weight(1f)) {
                            Text(m.categoryName(id), fontWeight = FontWeight.Medium)
                            Secondary("$n app${if (n == 1) "" else "s"} and sites")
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

@Composable
private fun NewCategoryDialog(m: ControlCenter, dismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var preset by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text("New category") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Choice(
                    "Start from", preset,
                    listOf("" to "Nothing (pick apps yourself)") + m.presets.mapNotNull { p -> p["preset"].str?.let { it to m.presetName(it) } },
                ) { p ->
                    if (name.isEmpty() || m.presets.any { it["name"].str == name }) name = if (p.isEmpty()) "" else m.presetName(p)
                    preset = p
                }
                OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), label = { Text("Name") }, singleLine = true)
            }
        },
        confirmButton = {
            TextButton({
                m.addCategory(name.trim(), preset.ifEmpty { null })
                dismiss()
            }, enabled = name.isNotBlank()) { Text("Create") }
        },
        dismissButton = { TextButton(dismiss) { Text("Cancel") } },
    )
}

@Composable
fun CategoryEditor(m: ControlCenter, id: String) {
    if (id !in m.categoryIds) return
    val category = m.categoryBinding(id)
    val c = category.value
    val presetMatchers = m.presetMatchers(c["preset"].str)
    val users = m.rulesUsing(id)
    var pickingApp by remember { mutableStateOf(false) }
    var addingSite by remember { mutableStateOf(false) }
    val matchers = c["matchers"].arr
    fun add(matcher: JsonElement) {
        if (matcher !in matchers) category.set(c.with("matchers", JsonArray(matchers + matcher)))
    }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        m.pending("category", id)?.let { WaitingCallout(m, it) }
        SectionCard {
            OutlinedTextField(
                category.text("name"), { category.setText("name", it) }, Modifier.fillMaxWidth(),
                label = { Text("Name") }, placeholder = { Text(m.categoryName(id)) }, singleLine = true,
            )
            Choice(
                "Built-in list", c["preset"].str ?: "",
                listOf("" to "None") + m.presets.mapNotNull { p -> p["preset"].str?.let { it to m.presetName(it) } },
            ) { category.set(c.with("preset", if (it.isEmpty()) JsonNull else JsonPrimitive(it))) }
            LabeledRow("Id") { Secondary(id) }
        }
        SectionCard(
            if (presetMatchers.isEmpty()) "Apps and websites" else "Your additions",
            footer = "A website covers its subdomains: youtube.com includes m.youtube.com.",
        ) {
            if (matchers.isEmpty()) Secondary(if (presetMatchers.isEmpty()) "Empty: add apps and websites." else "Nothing added to the built-in list.")
            matchers.forEachIndexed { i, matcher ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    MatcherView(matcher, Modifier.weight(1f))
                    RemoveButton { category.set(c.with("matchers", JsonArray(matchers.filterIndexed { j, _ -> j != i }))) }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AssistChip({ pickingApp = true }, { Text("App") }, leadingIcon = { Icon(Icons.Outlined.Add, null) })
                AssistChip({ addingSite = true }, { Text("Website") }, leadingIcon = { Icon(Icons.Outlined.Add, null) })
            }
        }
        if (presetMatchers.isNotEmpty()) {
            SectionCard("From the built-in list (${presetMatchers.size})") {
                presetMatchers.forEachIndexed { i, matcher ->
                    if (i > 0) HorizontalDivider()
                    MatcherView(matcher)
                }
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
        TextButton({ m.deleteCategory(id) }, enabled = users.isEmpty()) {
            Text("Delete category", color = if (users.isEmpty()) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outline)
        }
        if (users.isNotEmpty()) Secondary("Remove it from the rules above first.")
    }
    if (pickingApp) {
        AppPickerDialog({ pickingApp = false }) {
            add(jobj("kind" to "app_id", "pattern" to it))
            pickingApp = false
        }
    }
    if (addingSite) {
        WebsiteDialog({ addingSite = false }) {
            add(jobj("kind" to "domain", "pattern" to it))
            addingSite = false
        }
    }
}

@Composable
private fun MatcherView(matcher: JsonElement, modifier: Modifier = Modifier) {
    val p = matcher["pattern"].str ?: ""
    if (matcher["kind"].str == "app_id") AppLabel(p, modifier) else IconLabel(Icons.Outlined.Language, p, modifier)
}
