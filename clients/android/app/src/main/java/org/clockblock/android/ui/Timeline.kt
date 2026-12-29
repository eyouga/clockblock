// The timeline of a day (ADR 0043), of this phone and of the devices that
// share theirs, and what is kept of it. This phone's has apps only: the
// service can't see what is on the screen (ADR 0031).

package org.clockblock.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Devices
import androidx.compose.material.icons.outlined.HourglassEmpty
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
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
import org.clockblock.android.dateText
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
    val rows = remember(t) { (blocks + t["away"].arr).sortedByDescending { it["start_ms"].long ?: 0 } }
    var deleting by remember { mutableStateOf<DeleteOffer?>(null) }
    LaunchedEffect(Unit) { m.openTimeline() }
    LazyColumn(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Header(m, t) { deleting = it }
                if (m.sharing["asks"].bool == true) SharingQuestion(m)
                DeviceChips(m, t)
                if (m.timelineSettings["keep"].str == "off") Secondary("The timeline is off: nothing new is recorded, for screen time neither.")
                if (blocks.isEmpty()) {
                    Secondary(if ((t["short_blocks"].int ?: 0) > 0) "Only short visits that day." else "Nothing recorded that day.")
                } else {
                    DayBars(t, blocks, colors)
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
        items(rows) { b ->
            if (b["reason"].str == null) BlockRow(m, t, b, colors[b["target"]] ?: Color.Gray) { deleting = it } else AwayRow(b)
            HorizontalDivider(Modifier.padding(top = 12.dp))
        }
    }
    deleting?.let { DeleteDialog(m, it) { deleting = null } }
}

private fun deviceName(d: JsonElement?): String = if (d["id"].str == "this") "This phone" else d["name"].str ?: "?"

private fun deviceOf(t: JsonElement, b: JsonElement) = t["devices"].arr.firstOrNull { it["id"] == b["device"] }

/** Time of each device, when several have some; [together] has each moment once. */
fun perDevice(devices: List<JsonElement>, together: Long): String? {
    val used = devices.filter { (it["secs"].long ?: 0) > 0 }
    if (used.size < 2) return null
    val twice = used.sumOf { it["secs"].long ?: 0 } - together
    val each = used.map { "${deviceName(it)} ${humanDuration(it["secs"].long ?: 0)}" }
    return (each + if (twice >= 60) listOf("${humanDuration(twice)} at the same time") else emptyList()).joinToString(" · ")
}

/** All devices or one of them, once there are several. */
@Composable
fun DeviceChips(m: ControlCenter, t: JsonElement) {
    val devices = t["devices"].arr
    if (devices.size < 2) return
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(m.timelineDevice == "all", { m.showDevice("all") }, { Text("All devices") })
        devices.forEach { d ->
            val id = d["id"].str ?: ""
            FilterChip(m.timelineDevice == id, { m.showDevice(id) }, { Text(deviceName(d)) })
        }
    }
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
                    val whose = t["devices"].arr.firstOrNull { it["id"].str == m.timelineDevice }?.let { " on ${deviceName(it)}" } ?: ""
                    delete(DeleteOffer("Delete the timeline of this day$whose?", jobj("day" to day, "device" to m.timelineDevice)))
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

/** The day at a glance, from its first full hour to its last: a bar for each device. */
@Composable
private fun DayBars(t: JsonElement, blocks: List<JsonElement>, colors: Map<JsonElement, Color>) {
    val hour = 3_600_000L
    val from = (blocks.minOf { it["start_ms"].long ?: 0 } / hour) * hour
    val to = ((blocks.maxOf { it["end_ms"].long ?: 0 } + hour - 1) / hour) * hour
    val empty = MaterialTheme.colorScheme.surfaceVariant
    val several = t["devices"].arr.size > 1
    Column {
        t["devices"].arr.forEach { d ->
            val own = blocks.filter { it["device"] == d["id"] }
            if (own.isEmpty()) return@forEach
            if (several) Secondary("${deviceName(d)} · ${humanDuration(d["secs"].long ?: 0)}", Modifier.padding(top = 6.dp, bottom = 2.dp))
            Canvas(Modifier.fillMaxWidth().height(28.dp).clip(MaterialTheme.shapes.small)) {
                drawRect(empty)
                val scale = size.width / maxOf(hour, to - from)
                own.forEach { b ->
                    val x = ((b["start_ms"].long ?: 0) - from) * scale
                    val w = ((b["end_ms"].long ?: 0) - (b["start_ms"].long ?: 0)) * scale
                    drawRect(colors[b["target"]] ?: Color.Gray, Offset(x, 0f), Size(maxOf(1f, w), size.height))
                }
            }
        }
        Row {
            val time = android.text.format.DateFormat.getTimeFormat(LocalContext.current)
            Secondary(time.format(Date(from)), Modifier.weight(1f))
            Secondary(time.format(Date(to)))
        }
    }
}

/** Nobody was there, and why that is known (ADR 0055). */
@Composable
private fun AwayRow(b: JsonElement) {
    val why = when (b["reason"].str) {
        "no_input" -> "no input"
        "locked" -> "locked"
        else -> "screen off"
    }
    Row(Modifier.padding(start = 22.dp)) {
        Secondary("${clock(b["start_ms"])} – ${clock(b["end_ms"])} · away: $why", Modifier.weight(1f))
        Secondary(humanDuration(b["secs"].long ?: 0))
    }
}

@Composable
private fun BlockRow(m: ControlCenter, t: JsonElement, b: JsonElement, color: Color, delete: (DeleteOffer) -> Unit) {
    var menu by remember { mutableStateOf(false) }
    var open by remember(b["device"], b["source"], b["start_ms"]) { mutableStateOf(false) }
    val lines = b["lines"].arr
    val target = targetRef(b["target"])
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(10.dp).clip(CircleShape).background(color))
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            TargetView(m, target)
            (if (open) lines else lines.take(1)).forEach { l ->
                val title = l["title"].str ?: l["url"].str ?: ""
                Text(
                    if (open) "$title · ${humanDuration(l["secs"].long ?: 0)}" else title,
                    maxLines = if (open) 3 else 1, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            val more = lines.size - 1 + (b["more"].int ?: 0)
            if (lines.size > 1) {
                Text(
                    if (open) "Less" else "$more more",
                    Modifier.clickable { open = !open }.padding(vertical = 4.dp),
                    style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary,
                )
            }
            val whose = if (m.timelineDevice == "all" && t["devices"].arr.size > 1) " · ${deviceName(deviceOf(t, b))}" else ""
            Secondary("${clock(b["start_ms"])} – ${clock(b["end_ms"])}$whose")
        }
        Secondary(humanDuration(b["secs"].long ?: 0))
        Box {
            IconButton({ menu = true }) { Icon(Icons.Outlined.MoreVert, "More") }
            DropdownMenu(menu, { menu = false }) {
                DropdownMenuItem({ Text("Delete this…") }, {
                    menu = false
                    val what = jobj("from_ms" to b["start_ms"], "to_ms" to b["end_ms"], "target" to b["target"], "device" to b["device"])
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
        text = {
            val far = if (m.historyElsewhere) "It is deleted on the server and on your other devices too, on each when it next syncs. " else ""
            Text(far + "This can't be undone. Screen time goes down with it. Budgets stay as they are.")
        },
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

private val awayAfter = listOf(
    "60" to "1 minute", "180" to "3 minutes", "300" to "5 minutes", "600" to "10 minutes",
    "900" to "15 minutes", "1800" to "30 minutes", "3600" to "An hour",
)

/** What is kept on this phone: at once, no rule. */
@Composable
fun TimelineSection(m: ControlCenter) {
    val s = m.timelineSettings
    val keep = s["keep"].str ?: "1y"
    var deleting by remember { mutableStateOf<DeleteOffer?>(null) }
    val reach = if (m.historyElsewhere) "Also what your other devices did, while they share it." else "It stays on this phone."
    SectionCard("Timeline", footer = "Which app was in front, from when to when. $reach Screen time is worked out from it: with nothing kept, there is none.") {
        Choice("Keep on this phone", keep, lengths + if (lengths.any { it.first == keep }) emptyList() else listOf(keep to keep)) {
            m.configureTimeline(jobj("keep" to it))
        }
        // Of a computer: a phone's screen goes off by itself.
        if (m.sharing["devices"].arr.isNotEmpty()) {
            val away = (s["away_after_secs"].int ?: 180).toString()
            val other = if (awayAfter.any { it.first == away }) emptyList() else listOf(away to humanDuration(away.toLong()))
            Choice("At a computer, away without input for", away, awayAfter + other) {
                m.configureTimeline(jobj("away_after_secs" to it.toInt()))
            }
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
    SharingSection(m)
    deleting?.let { DeleteDialog(m, it) { deleting = null } }
}

// MARK: shared between devices

private fun lengthText(keep: String) = lengths.firstOrNull { it.first == keep }?.second ?: keep

/** Asked once for the whole account, before anything is sent. */
@Composable
private fun SharingQuestion(m: ControlCenter) {
    var titles by remember { mutableStateOf(true) }
    val s = m.sharing
    val longest = s["max_detail"].str ?: "forever"
    val kept = if (longest == "forever") "for ever" else "for up to: ${lengthText(longest).lowercase()}"
    SectionCard("Show all your devices in one timeline?", Icons.Outlined.Devices) {
        Text(
            "Each of your devices would send its timeline to your server, what is recorded already too, and show what " +
                "the others did, also offline. That is which app or website was in front, and from when to when.",
            style = MaterialTheme.typography.bodyMedium,
        )
        Secondary(
            "The server keeps it $kept, each device as long as its own settings say. Whoever runs the server can read it. " +
                "So can anyone who opens one of your devices: this phone would show what you did on your computer. " +
                "You can delete it or stop at any time.",
        )
        if (s["titles_allowed"].bool == true) {
            SwitchRow("With window titles and page addresses", titles) { titles = it }
        } else {
            Secondary("Titles and page addresses stay on each device: the server doesn't take them.")
        }
        Button({ m.configureSharing(jobj("titles" to titles)) }, Modifier.fillMaxWidth(), enabled = !m.sharingBusy) {
            Text(if (m.sharingBusy) "Sending…" else "Share between my devices")
        }
        OutlinedButton({ m.configureSharing(jobj("detail" to "off")) }, Modifier.fillMaxWidth(), enabled = !m.sharingBusy) {
            Text("Keep it on each device")
        }
    }
}

/** What the server keeps of all devices; nothing without a server. */
@Composable
private fun SharingSection(m: ControlCenter) {
    val s = m.sharing
    val outdated = s["outdated"].bool == true
    if (s["supported"].bool != true && !outdated) return
    if (s["asks"].bool == true) return SharingQuestion(m)
    val keep = s["detail"].str ?: "off"
    SectionCard(
        "Timeline of all your devices",
        footer = "For your whole account. Whoever runs the server can read what it keeps.",
    ) {
        when {
            outdated -> Text("Your server is too old for this: each device keeps its own timeline until it is updated.")
            s["max_detail"].str == "off" -> Text("Whoever runs your server turned this off: each device keeps its own timeline.")
            else -> {
                val choices = lengths.map { (v, t) -> v to if (v == "off") "Nothing: don't share" else t }
                Choice("Keep on the server", keep, choices + if (choices.any { it.first == keep }) emptyList() else listOf(keep to keep)) {
                    if (!m.sharingBusy) m.configureSharing(jobj("detail" to it))
                }
                s["max_detail"].str?.takeIf { it != "forever" }?.let {
                    Secondary("Your server keeps no more than: ${lengthText(it).lowercase()}.")
                }
                if (s["titles_allowed"].bool == true && keep != "off") {
                    SwitchRow("Send titles and page addresses", s["titles"].bool == true) {
                        if (!m.sharingBusy) m.configureSharing(jobj("titles" to it))
                    }
                }
                s["shortens_at_ms"].long?.let { at ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Outlined.HourglassEmpty, null, tint = MaterialTheme.colorScheme.error)
                        Spacer(Modifier.width(10.dp))
                        Text("The server deletes what is older on ${dateText(at)}. Choose a longer time to keep it.")
                    }
                }
                val names = s["devices"].arr.mapNotNull { it["name"].str }
                if (names.isNotEmpty()) Secondary("Other devices: ${names.joinToString(", ")}")
            }
        }
        s["last_error"].str?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
    }
}
