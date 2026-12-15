// Changes: what is waiting, and every change ever applied (with diffs).

package org.clockblock.android.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.HourglassTop
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.LockOpen
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import kotlinx.serialization.json.JsonElement
import org.clockblock.android.bool
import org.clockblock.android.dateText
import org.clockblock.android.get
import org.clockblock.android.humanDuration
import org.clockblock.android.jsonDiff
import org.clockblock.android.long
import org.clockblock.android.str

@Composable
fun ChangesScreen(m: ControlCenter) {
    var query by remember { mutableStateOf("") }
    val q = query.lowercase()
    val history = if (q.isEmpty()) m.history else m.history.filter {
        (it["summary"].str ?: "").lowercase().contains(q) ||
            (it["item_id"].str ?: "").lowercase().contains(q) ||
            (it["new"]["name"].str ?: it["old"]["name"].str ?: "").lowercase().contains(q)
    }
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item {
            SectionCard("Waiting", footer = "Looser changes wait before they apply. Withdrawing one keeps the rule as it is now.") {
                if (m.pending.isEmpty()) Secondary("No change is waiting.")
                m.pending.forEach { p ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Outlined.HourglassTop, null, tint = Orange)
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(m.describeChange(p))
                            Secondary(
                                "Applies ${dateText(p["effective_ms"].long ?: 0)} (in ${humanDuration(p["effective_in_secs"].long ?: 0)})",
                            )
                        }
                        if (m.devOn) TextButton({ m.applyPending(p["id"].long ?: 0) }) { Text("Apply now") }
                        TextButton({ m.cancelPending(p["id"].long ?: 0) }) { Text("Withdraw") }
                    }
                }
            }
        }
        item {
            Text(
                "History", Modifier.padding(start = 4.dp, top = 8.dp),
                style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary,
            )
        }
        item {
            OutlinedTextField(
                query, { query = it }, Modifier.fillMaxWidth(), placeholder = { Text("Filter") },
                leadingIcon = { Icon(Icons.Outlined.Search, null) }, singleLine = true,
            )
        }
        if (history.isEmpty()) item { Secondary("No change yet.", Modifier.padding(4.dp)) }
        itemsIndexed(history, key = { i, h -> "${h["id"].long ?: i}" }) { _, h -> HistoryRow(h) }
    }
}

@Composable
private fun HistoryRow(entry: JsonElement) {
    var open by remember { mutableStateOf(false) }
    val dir = entry["direction"].str ?: ""
    val kind = entry["kind"].str ?: ""
    val name = (entry["new"]["name"].str ?: entry["old"]["name"].str)?.takeIf { it.isNotEmpty() } ?: entry["item_id"].str ?: ""
    val title = when (kind) {
        "settings" -> "Settings"
        "category" -> "Category “$name”"
        else -> "Rule “$name”"
    }
    Card(
        Modifier.fillMaxWidth().clickable { open = !open },
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    when (dir) {
                        "tighten" -> Icons.Outlined.Lock
                        "loosen" -> Icons.Outlined.LockOpen
                        else -> Icons.Outlined.RadioButtonUnchecked
                    },
                    when (dir) {
                        "tighten" -> "Stricter"
                        "loosen" -> "Looser"
                        else -> "No effect on limits"
                    },
                    tint = when (dir) {
                        "tighten" -> Blue
                        "loosen" -> Orange
                        else -> MaterialTheme.colorScheme.outline
                    },
                )
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(title, fontWeight = FontWeight.Medium)
                    Secondary(entry["summary"].str ?: "")
                    Secondary(
                        dateText(entry["at_ms"].long ?: 0) + if (entry["delayed"].bool == true) " · after waiting" else "",
                    )
                }
            }
            AnimatedVisibility(open) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    jsonDiff(entry["old"], entry["new"]).forEach { l ->
                        Column {
                            Text(
                                l.path.ifEmpty { "(whole item)" }, fontFamily = FontFamily.Monospace,
                                style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Text(
                                l.old, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall, color = Red,
                                textDecoration = if (l.old != "—") TextDecoration.LineThrough else null,
                            )
                            Text(l.new, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall, color = Green)
                        }
                    }
                }
            }
        }
    }
}
