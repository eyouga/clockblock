// Dev mode (ADR 0036): developer tools for alpha testing.

package org.clockblock.android.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch

@Composable
fun DevSection(m: ControlCenter) {
    SectionCard(
        "Developer",
        footer = if (m.devOn) {
            "Every change applies at once, waiting changes can be applied now, budgets can be reset, and test blocks may last up to a day. Logged in the history."
        } else {
            "For trying clockblock out while it is in alpha. While on, nothing protects your rules: changes apply at once."
        },
    ) {
        LabeledRow("Dev mode") { Switch(m.devOn, { m.setDev(it) }) }
        if (m.devOn) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton({ m.resetUsage() }) { Text("Reset usage") }
                OutlinedButton({ m.showTest = true }) { Text("Test blocking…") }
                OutlinedButton({ m.showRaw = true }) { Text("Raw state…") }
            }
        }
    }
}

/** What the core decided, as JSON. */
@Composable
fun RawStateDialog(m: ControlCenter) {
    var text by remember { mutableStateOf("Loading…") }
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboardManager.current
    LaunchedEffect(Unit) { text = m.rawState() }
    AlertDialog(
        onDismissRequest = { m.showRaw = false },
        title = { Text("Raw state") },
        text = {
            Row(Modifier.heightIn(max = 480.dp).verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())) {
                Text(text, fontFamily = FontFamily.Monospace, fontSize = 11.sp)
            }
        },
        confirmButton = { TextButton({ m.showRaw = false }) { Text("Done") } },
        dismissButton = {
            Row {
                TextButton({ scope.launch { text = m.rawState() } }) { Text("Refresh") }
                TextButton({ clipboard.setText(AnnotatedString(text)) }) { Text("Copy") }
            }
        },
    )
}
