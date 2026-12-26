// Screen time by day, week or month: a chart, categories, apps and sites,
// each with shortcuts to limit it.

package org.clockblock.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Apps
import androidx.compose.material.icons.outlined.Category
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.ViewTimeline
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
import java.util.Locale

@Composable
fun ScreenTimeScreen(m: ControlCenter) {
    val s = m.screen
    val today = m.today
    val atToday = m.endDay == null || m.endDay == today
    fun shift(dir: Int) {
        val t = today ?: return
        val end = (m.endDay ?: t) + dir * m.span.days
        m.setRange(endDay = if (end >= t) null else end)
    }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        LaunchedEffect(Unit) { m.openTimeline() }
        DeviceChips(m, s)
        Segmented(m.span.name, Span.entries.map { it.name to it.title }) { m.setRange(span = Span.valueOf(it)) }
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton({ shift(-1) }, enabled = (s["from_day"].int ?: 0) > (s["first_day"].int ?: Int.MAX_VALUE)) { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowLeft, "Earlier") }
            Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(rangeTitle(s), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                val total = s["total_secs"].long ?: 0
                val days = maxOf(1, s["days"].arr.size)
                Secondary(
                    if (days > 1) "${humanDuration(total)} in all, ${humanDuration(total / days)} a day" else "${humanDuration(total)} of screen time",
                )
            }
            IconButton({ shift(1) }, enabled = !atToday) { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, "Later") }
        }
        if (!atToday) {
            TextButton({ m.setRange(endDay = null) }, Modifier.align(Alignment.CenterHorizontally)) { Text("Back to today") }
        }
        if (s["recording"].bool == false) {
            Secondary("The timeline is off, and screen time is worked out from it: nothing is recorded.")
        }
        Chart(s)
        if (m.timelineDevice == "all") perDevice(s["devices"].arr, s["total_secs"].long ?: 0)?.let { Secondary(it) }
        SectionCard {
            NavRow(Icons.Outlined.ViewTimeline, "Timeline", "What was in front, from when to when") {
                // The day looked at, or the last one of the range.
                m.showDay(m.endDay)
                m.open(Page.Timeline)
            }
        }
        val cats = s["categories"].arr
        if (cats.isNotEmpty()) {
            SectionCard("Categories", Icons.Outlined.Category) {
                val top = maxOf(1, cats.first()["secs"].long ?: 1)
                cats.forEach { c ->
                    val id = c["id"].str ?: ""
                    UsageRow(m, jobj("category" to id), c["secs"].long ?: 0, top, null)
                }
            }
        }
        SectionCard("Apps", Icons.Outlined.Apps) {
            val apps = s["apps"].arr
            if (apps.isEmpty()) Secondary("Nothing recorded.")
            Targets(m, apps)
        }
        val domains = s["domains"].arr
        if (domains.isNotEmpty()) {
            SectionCard("Websites (from your computer)", Icons.Outlined.Language) { Targets(m, domains) }
        }
    }
}

@Composable
private fun Targets(m: ControlCenter, items: List<JsonElement>) {
    val top = maxOf(1, items.firstOrNull()?.get("secs")?.long ?: 1)
    items.take(30).forEachIndexed { i, t ->
        if (i > 0) HorizontalDivider()
        val cats = t["categories"].arr.mapNotNull { it.str }.map { m.categoryName(it) }
        UsageRow(m, targetRef(t["target"]), t["secs"].long ?: 0, top, cats.joinToString(", ").ifEmpty { null })
    }
}

@Composable
private fun UsageRow(m: ControlCenter, target: JsonElement, secs: Long, top: Long, caption: String?) {
    var menu by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            TargetView(m, target, Modifier.weight(1f))
            Secondary(humanDuration(secs))
            Box {
                IconButton({ menu = true }) { Icon(Icons.Outlined.MoreVert, "Limit") }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text("Set a daily budget…") }, {
                        menu = false
                        m.addRule("budget", target)
                    })
                    DropdownMenuItem({ Text("Block on a schedule…") }, {
                        menu = false
                        m.addRule("schedule", target)
                    })
                    if (target["category"].isNull) {
                        m.categoryIds.forEach { id ->
                            DropdownMenuItem({ Text("Add to ${m.categoryName(id)}") }, {
                                menu = false
                                m.add(target, id)
                                m.open(Page.Category(id))
                            })
                        }
                    }
                }
            }
        }
        ShareBar(secs.toDouble() / top, MaterialTheme.colorScheme.secondary)
        caption?.let { Secondary(it) }
    }
}

private val iso = DateTimeFormatter.ISO_LOCAL_DATE

private fun rangeTitle(s: JsonElement): String {
    val days = s["days"].arr
    val first = days.firstOrNull()?.get("date")?.str ?: return "Screen time"
    val last = days.last()["date"].str ?: return "Screen time"
    if (days.size == 1) {
        val t = s["today"].int
        if (s["to_day"].int == t) return "Today"
        if (t != null && s["to_day"].int == t - 1) return "Yesterday"
        return LocalDate.parse(last, iso).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.FULL))
    }
    val short = DateTimeFormatter.ofPattern("d MMM", Locale.getDefault())
    return "${LocalDate.parse(first, iso).format(short)} – ${LocalDate.parse(last, iso).format(short)}"
}

private data class Bar(val label: String, val value: Double)

/** Minutes per hour for one day; hours per day for longer ranges. */
@Composable
private fun Chart(s: JsonElement) {
    val days = s["days"].arr
    val hourly = days.size <= 1
    val bars: List<Bar> = if (hourly) {
        val hours = s["hours"].arr.map { it.long ?: 0 }
        val start = s["day_start_hour"].int ?: 0
        (0 until 24).map { i ->
            val h = (start + i) % 24
            Bar(if (i % 6 == 0) "%02d".format(h) else "", (hours.getOrNull(h) ?: 0) / 60.0)
        }
    } else {
        val many = days.size > 10
        days.mapIndexed { i, d ->
            val date = d["date"].str?.let { LocalDate.parse(it, iso) }
            val label = when {
                date == null -> ""
                many -> if (i % 5 == 0) date.dayOfMonth.toString() else ""
                else -> date.dayOfWeek.getDisplayName(java.time.format.TextStyle.SHORT, Locale.getDefault())
            }
            Bar(label, (d["secs"].long ?: 0) / 3600.0)
        }
    }
    val maxV = maxOf(bars.maxOfOrNull { it.value } ?: 0.0, if (hourly) 10.0 else 1.0)
    val color = MaterialTheme.colorScheme.primary
    val grid = MaterialTheme.colorScheme.outlineVariant
    val labelColor = MaterialTheme.colorScheme.onSurfaceVariant
    val measurer: TextMeasurer = rememberTextMeasurer()
    val style = TextStyle(fontSize = 11.sp, color = labelColor)
    Column {
        Canvas(Modifier.fillMaxWidth().height(180.dp)) {
            val bottom = size.height - 18.dp.toPx()
            val slot = size.width / bars.size
            val bw = slot * 0.66f
            drawLine(grid, Offset(0f, bottom), Offset(size.width, bottom), 1.dp.toPx())
            drawLine(grid, Offset(0f, 0f), Offset(size.width, 0f), 1.dp.toPx())
            bars.forEachIndexed { i, b ->
                val h = (b.value / maxV * bottom).toFloat()
                if (h > 0f) {
                    drawRoundRect(
                        color, Offset(i * slot + (slot - bw) / 2, bottom - h), Size(bw, h),
                        CornerRadius(3.dp.toPx(), 3.dp.toPx()),
                    )
                }
                if (b.label.isNotEmpty()) {
                    drawText(measurer, b.label, Offset(i * slot, bottom + 3.dp.toPx()), style)
                }
            }
        }
        Secondary(
            if (hourly) "Minutes per hour (top: ${maxV.toInt()} min)" else "Hours per day (top: ${"%.1f".format(maxV)} h)",
        )
    }
}
