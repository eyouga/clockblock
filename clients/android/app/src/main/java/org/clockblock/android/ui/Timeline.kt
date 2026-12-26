// The timeline of a day on this phone (ADR 0043), and what is kept of it.
// Apps only: the service can't see what is on the screen (ADR 0031).

package org.clockblock.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.HourglassEmpty
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.serialization.json.JsonElement
import org.clockblock.android.arr
import org.clockblock.android.bool
import org.clockblock.android.get
import org.clockblock.android.humanDuration
import org.clockblock.android.int
import org.clockblock.android.isNull
import org.clockblock.android.jobj
import org.clockblock.android.long
import org.clockblock.android.str
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Date

/** Told apart by eye next to each other; the rest is grey. */
private val palette = listOf(
    Color(0xFF4C8DF6), Color(0xFFF28C38), Color(0xFF3DA35D), Color(0xFFE0569B),
    Color(0xFF8E62D9), Color(0xFF2BA3A3), Color(0xFFD9B310), Color(0xFFD9483B),
)

private class DeleteOffer(val title: String, val params: JsonElement)

@Composable
fun TimelineScreen(m: ControlCenter) {
    val t = m.timeline
    // A browser is left out where its sites say more.
    val blocks = remember(t) { t["blocks"].arr.filter { it["covered"].bool != true } }
    val colors = remember(blocks) {
        // The most used get one, in the order they came up: a colour then
        // doesn't move when one app's time overtakes another's.
        val top = blocks.groupBy { it["target"] }.entries
            .sortedByDescending { (_, b) -> b.sumOf { it["secs"].long ?: 0 } }
            .take(palette.size).map { it.key }.toSet()
        blocks.map { it["target"] }.distinct().filter { it in top }.zip(palette).toMap()
    }
    var deleting by remember { mutableStateOf<DeleteOffer?>(null) }
    LaunchedEffect(Unit) { m.showDay(m.timelineDay) }
    LazyColumn(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Header(m, t) { deleting = it }
                if (m.timelineSettings["keep"].str == "off") Secondary("The timeline is off: nothing new is recorded.")
                if (blocks.isEmpty()) {
                    Secondary(if ((t["short_blocks"].int ?: 0) > 0) "Only short visits that day." else "Nothing recorded that day.")
                } else {
                    DayBar(blocks, colors)
                }
                val short = t["short_blocks"].int ?: 0
                if (short > 0 || m.timelineShort) {
                    SwitchRow(
                        if (m.timelineShort) "Visits under a minute" else "Visits under a minute ($short, ${humanDuration(t["short_secs"].long ?: 0)})",
                        m.timelineShort,
                    ) { m.showShort(it) }
                }
            }
        }
        items(blocks.asReversed()) { b ->
            BlockRow(m, b, colors[b["target"]] ?: Color.Gray) { deleting = it }
            HorizontalDivider(Modifier.padding(top = 12.dp))
        }
    }
    deleting?.let { DeleteDialog(m, it) { deleting = null } }
}

@Composable
private fun Header(m: ControlCenter, t: JsonElement, delete: (DeleteOffer) -> Unit) {
    val today = t["today"].int ?: 0
    val day = t["day"].int ?: today
    val first = t["first_day"].int ?: today
    var menu by remember { mutableStateOf(false) }
    fun show(d: Int) = m.showDay(if (d >= today) null else d)
    Row(verticalAlignment = Alignment.CenterVertically) {
        IconButton({ show(day - 1) }, enabled = day > first) { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowLeft, "Earlier") }
        Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
            val name = when {
                t.isNull || day == today -> "Today"
                day == today - 1 -> "Yesterday"
                else -> LocalDate.ofEpochDay(day.toLong()).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.FULL))
            }
            Text(name, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
            Secondary("${humanDuration(t["secs"].long ?: 0)} with something in front")
        }
        IconButton({ show(day + 1) }, enabled = day < today) { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, "Later") }
        Box {
            IconButton({ menu = true }) { Icon(Icons.Outlined.MoreVert, "More") }
            DropdownMenu(menu, { menu = false }) {
                DropdownMenuItem({ Text("Delete this day…") }, {
                    menu = false
                    delete(DeleteOffer("Delete the timeline of this day?", jobj("day" to day)))
                })
                DropdownMenuItem({ Text("What is kept…") }, {
                    menu = false
                    m.open(Page.Settings)
                })
            }
        }
    }
}

@Composable
private fun clock(ms: JsonElement?): String =
    android.text.format.DateFormat.getTimeFormat(LocalContext.current).format(Date(ms?.long ?: 0))

/** The day at a glance, from its first full hour to its last. */
@Composable
private fun DayBar(blocks: List<JsonElement>, colors: Map<JsonElement, Color>) {
    val hour = 3_600_000L
    val from = (blocks.minOf { it["start_ms"].long ?: 0 } / hour) * hour
    val to = ((blocks.maxOf { it["end_ms"].long ?: 0 } + hour - 1) / hour) * hour
    val empty = MaterialTheme.colorScheme.surfaceVariant
    Column {
        Canvas(Modifier.fillMaxWidth().height(28.dp).clip(MaterialTheme.shapes.small)) {
            drawRect(empty)
            val scale = size.width / maxOf(hour, to - from)
            blocks.forEach { b ->
                val x = ((b["start_ms"].long ?: 0) - from) * scale
                val w = ((b["end_ms"].long ?: 0) - (b["start_ms"].long ?: 0)) * scale
                drawRect(colors[b["target"]] ?: Color.Gray, Offset(x, 0f), Size(maxOf(1f, w), size.height))
            }
        }
        Row {
            val time = android.text.format.DateFormat.getTimeFormat(LocalContext.current)
            Secondary(time.format(Date(from)), Modifier.weight(1f))
            Secondary(time.format(Date(to)))
        }
    }
}

@Composable
private fun BlockRow(m: ControlCenter, b: JsonElement, color: Color, delete: (DeleteOffer) -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val target = targetRef(b["target"])
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(10.dp).clip(CircleShape).background(color))
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            TargetView(m, target)
            b["lines"].arr.firstOrNull()?.let { l ->
                Text(
                    l["title"].str ?: l["url"].str ?: "", maxLines = 1, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            Secondary("${clock(b["start_ms"])} – ${clock(b["end_ms"])}")
        }
        Secondary(humanDuration(b["secs"].long ?: 0))
        Box {
            IconButton({ menu = true }) { Icon(Icons.Outlined.MoreVert, "More") }
            DropdownMenu(menu, { menu = false }) {
                DropdownMenuItem({ Text("Delete this…") }, {
                    menu = false
                    val what = jobj("from_ms" to b["start_ms"], "to_ms" to b["end_ms"], "target" to b["target"])
                    delete(DeleteOffer("Delete this from the timeline?", what))
                })
                DropdownMenuItem({ Text("Delete it from every day…") }, {
                    menu = false
                    val name = m.targetLabel(target)
                    delete(DeleteOffer("Delete $name from the whole timeline?", jobj("target" to b["target"])))
                })
            }
        }
    }
}

@Composable
private fun DeleteDialog(m: ControlCenter, offer: DeleteOffer, close: () -> Unit) {
    AlertDialog(
        onDismissRequest = close,
        title = { Text(offer.title) },
        text = { Text("This can't be undone. Screen time per hour and budgets stay as they are.") },
        confirmButton = {
            TextButton({
                m.deleteTimeline(offer.params)
                close()
            }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton(close) { Text("Cancel") } },
    )
}

private val lengths = listOf(
    "off" to "Nothing", "30d" to "30 days", "90d" to "90 days", "1y" to "A year",
    "2y" to "2 years", "5y" to "5 years", "forever" to "For ever",
)

/** What is kept on this phone: at once, no rule. */
@Composable
fun TimelineSection(m: ControlCenter) {
    val s = m.timelineSettings
    val keep = s["keep"].str ?: "1y"
    var deleting by remember { mutableStateOf<DeleteOffer?>(null) }
    SectionCard("Timeline", footer = "Which app was in front, from when to when. It stays on this phone.") {
        Choice("Keep on this phone", keep, lengths + if (lengths.any { it.first == keep }) emptyList() else listOf(keep to keep)) {
            m.configureTimeline(jobj("keep" to it))
        }
        s["deletes"]["stretches"].int?.let { n ->
            val at = s["deletes"]["at_ms"].long ?: 0
            val time = android.text.format.DateUtils.formatDateTime(
                LocalContext.current, at,
                android.text.format.DateUtils.FORMAT_SHOW_DATE or android.text.format.DateUtils.FORMAT_SHOW_TIME,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.HourglassEmpty, null, tint = MaterialTheme.colorScheme.error)
                Spacer(Modifier.width(10.dp))
                Text("$n older entries are deleted on $time. Choose a longer time to keep them.")
            }
        }
        OutlinedButton(
            { deleting = DeleteOffer("Delete the whole timeline?", jobj("all" to true)) },
            enabled = (s["stretches"].int ?: 0) > 0,
        ) { Text("Delete the timeline…") }
    }
    deleting?.let { DeleteDialog(m, it) { deleting = null } }
}
