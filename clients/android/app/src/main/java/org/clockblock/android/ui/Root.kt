// Window layout: tabs, pages pushed over them, the save bar and the review.

@file:OptIn(ExperimentalMaterial3Api::class)

package org.clockblock.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Undo
import androidx.compose.material.icons.outlined.BarChart
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.HourglassTop
import androidx.compose.material.icons.automirrored.outlined.Rule
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.WbSunny
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import org.clockblock.android.dateText
import org.clockblock.android.get
import org.clockblock.android.long

@Composable
fun AppRoot(m: ControlCenter) {
    val page = m.pages.lastOrNull()
    BackHandler(enabled = page != null) { m.back() }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(title(m, page), maxLines = 1) },
                navigationIcon = {
                    if (page != null) {
                        IconButton({ m.back() }) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, "Back") }
                    }
                },
            )
        },
        bottomBar = {
            Column {
                if (m.dirty) SaveBar(m)
                if (page == null) {
                    NavigationBar {
                        Tab.entries.forEach { t ->
                            NavigationBarItem(
                                selected = m.tab == t,
                                onClick = { m.show(t) },
                                icon = {
                                    val badge = if (t == Tab.More) m.pending.size else 0
                                    BadgedBox(badge = { if (badge > 0) Badge { Text("$badge") } }) {
                                        Icon(tabIcon(t), null)
                                    }
                                },
                                label = { Text(t.title) },
                            )
                        }
                    }
                }
            }
        },
        floatingActionButton = { if (page == null && m.tab == Tab.Rules) NewRuleButton(m) },
    ) { padding ->
        // Shrinks above the keyboard, so the field being typed in stays in view.
        Box(Modifier.padding(padding).consumeWindowInsets(padding).imePadding().fillMaxSize()) {
            when (page) {
                is Page.Rule -> RuleEditor(m, page.id)
                is Page.Category -> CategoryEditor(m, page.id)
                Page.Categories -> CategoriesScreen(m)
                Page.Changes -> ChangesScreen(m)
                Page.Settings -> SettingsScreen(m)
                Page.Server -> ServerScreen(m)
                Page.Timeline -> TimelineScreen(m)
                null -> when (m.tab) {
                    Tab.Today -> TodayScreen(m)
                    Tab.ScreenTime -> ScreenTimeScreen(m)
                    Tab.Rules -> RulesScreen(m)
                    Tab.More -> MoreScreen(m)
                }
            }
        }
    }
    m.review?.let { ReviewSheet(m, it) }
    m.error?.let {
        AlertDialog(
            onDismissRequest = { m.error = null },
            title = { Text("Not saved") },
            text = { Text(it) },
            confirmButton = { TextButton({ m.error = null }) { Text("OK") } },
        )
    }
    if (m.showTest) {
        TestDialog(
            onDismiss = { m.showTest = false },
            maxMinutes = if (m.devOn) 24 * 60 else 10,
            start = {
                m.startTest(it)
                m.showTest = false
            },
        )
    }
    if (m.showRaw) RawStateDialog(m)
    if (m.showBypass) {
        BypassDialog(
            scopeText = "Lifts every limit for a while. It is logged with your reason.",
            targets = null,
            onDismiss = { m.showBypass = false },
            onStarted = { m.showBypass = false },
            start = { m.startBypass(it) },
            settings = { m.desired["settings"]["bypass"] },
        )
    }
}

private fun tabIcon(t: Tab): ImageVector = when (t) {
    Tab.Today -> Icons.Outlined.WbSunny
    Tab.ScreenTime -> Icons.Outlined.BarChart
    Tab.Rules -> Icons.AutoMirrored.Outlined.Rule
    Tab.More -> Icons.Outlined.MoreHoriz
}

private fun title(m: ControlCenter, page: Page?): String = when (page) {
    is Page.Rule -> m.ruleName(page.id)
    is Page.Category -> m.categoryName(page.id)
    Page.Categories -> "Categories"
    Page.Changes -> "Changes"
    Page.Settings -> "Settings"
    Page.Server -> "Server"
    Page.Timeline -> "Timeline"
    null -> if (m.tab == Tab.Today) "Clockblock" else m.tab.title
}

@Composable
private fun SaveBar(m: ControlCenter) {
    Surface(tonalElevation = 3.dp) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Outlined.Edit, null, tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.width(8.dp))
            Text("Unsaved changes", Modifier.weight(1f))
            TextButton({ m.discard() }) { Text("Discard") }
            Button({ m.startReview() }) { Text("Review") }
        }
    }
}

@Composable
private fun ReviewSheet(m: ControlCenter, report: ReviewReport) {
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet({ m.review = null }, sheetState = state) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(PaddingValues(24.dp, 0.dp, 24.dp, 24.dp)),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Text("Review changes", style = MaterialTheme.typography.headlineSmall)
            if (report.isEmpty) Secondary("Nothing changes: this is already what you asked for.")
            if (report.applied.isNotEmpty()) {
                Group("Applies now", Icons.Outlined.CheckCircle, Green, report.applied.map { m.describeChange(it) })
            }
            if (report.waiting.isNotEmpty()) {
                Group(
                    "Waits before applying", Icons.Outlined.HourglassTop, Orange,
                    report.waiting.map { "${m.describeChange(it)} — on ${dateText(it["effective_ms"].long ?: 0)}" },
                )
                Secondary("Looser changes wait, so a weak moment can't undo your rules. You can withdraw them in Changes until then.")
            }
            if (report.withdrawn.isNotEmpty()) {
                Group("Withdrawn", Icons.AutoMirrored.Outlined.Undo, Blue, report.withdrawn)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.End)) {
                OutlinedButton({ m.review = null }) { Text("Cancel") }
                Button({ if (report.isEmpty) m.review = null else m.save(report) }, enabled = !m.saving) {
                    Text(if (report.isEmpty) "Close" else "Save")
                }
            }
        }
    }
}

@Composable
private fun Group(title: String, icon: ImageVector, color: Color, lines: List<String>) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(icon, null, tint = color)
            Spacer(Modifier.width(8.dp))
            Text(title, color = color, fontWeight = FontWeight.SemiBold)
        }
        lines.forEach { Text("• $it") }
    }
}
