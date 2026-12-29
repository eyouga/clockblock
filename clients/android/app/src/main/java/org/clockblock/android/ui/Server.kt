// Syncing with a clockblock server (ADR 0039): join with an enrollment
// code, see how syncing goes, leave.

package org.clockblock.android.ui

import android.os.Build
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import org.clockblock.android.arr
import org.clockblock.android.bool
import org.clockblock.android.get
import org.clockblock.android.humanDuration
import org.clockblock.android.long
import org.clockblock.android.str

/** One line for the More tab. */
fun syncSummary(m: ControlCenter): String {
    if (!m.enrolled) return "Not connected: rules stay on this phone"
    val host = m.sync["server"].str?.substringAfter("://") ?: "the server"
    val problem = m.sync["last_error"].str
    return when {
        problem != null -> "$host · $problem"
        m.sync["unreadable"].arr.isNotEmpty() -> "$host · update Clockblock on this phone"
        m.sync["joined"].bool != true -> "$host · joining…"
        else -> "$host · synced ${ago(m.sync["last_sync_ms"].long)}"
    }
}

private fun ago(ms: Long?): String {
    if (ms == null) return "never"
    val secs = (System.currentTimeMillis() - ms) / 1000
    return if (secs < 60) "just now" else "${humanDuration(secs / 60 * 60)} ago"
}

@Composable
fun ServerScreen(m: ControlCenter) {
    Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        if (m.enrolled) Enrolled(m) else Join(m)
        m.syncReport?.let { Secondary(it, Modifier.padding(horizontal = 4.dp)) }
    }
}

@Composable
private fun Join(m: ControlCenter) {
    var url by rememberSaveable { mutableStateOf("") }
    var code by rememberSaveable { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf(Build.MODEL ?: "phone") }
    val http = m.sync["http_allowed"].bool == true
    SectionCard(
        "Join a server",
        footer = "Your rules then sync with your other devices. The first device's rules become the server's; " +
            "a later one merges: everything either had, the stricter version of each. " +
            "If your devices share their timeline, this phone's is sent too, what is recorded already included. " +
            "Get a code from the server's operator (clockblock-server device code <you>).",
    ) {
        OutlinedTextField(
            url, { url = it.trim() }, Modifier.fillMaxWidth(),
            label = { Text("Server") },
            placeholder = { Text(if (http) "http://192.168.1.20:8080" else "https://cb.example.org") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
        )
        OutlinedTextField(
            code, { code = it.uppercase() }, Modifier.fillMaxWidth(),
            label = { Text("Enrollment code") },
            placeholder = { Text("ABCD-EFGH-JKLM") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters),
        )
        OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), label = { Text("This phone's name") }, singleLine = true)
        Button(
            { m.enroll(url, code, name) },
            enabled = !m.syncing && url.isNotBlank() && code.isNotBlank() && name.isNotBlank(),
        ) { Text(if (m.syncing) "Joining…" else "Join") }
    }
}

@Composable
private fun Enrolled(m: ControlCenter) {
    var leaving by remember { mutableStateOf(false) }
    val s = m.sync
    SectionCard(
        "Server",
        footer = "Edits apply here at once, as before, and go to the server; it decides for all your devices " +
            "(a looser change waits there too). Changes from your other devices show in Changes, marked “synced”.",
    ) {
        Row2("Server", s["server"].str ?: "?")
        Row2("Account", s["user_name"].str ?: "?")
        Row2("This phone", s["device_name"].str ?: "?")
        HorizontalDivider()
        Row2("Last sync", if (s["joined"].bool == true) ago(s["last_sync_ms"].long) else "not joined yet")
        s["queued"].long?.takeIf { it > 0 }?.let { Row2("To send", "$it change${if (it == 1L) "" else "s"}") }
        val unreadable = s["unreadable"].arr.mapNotNull { it.str }
        if (unreadable.isNotEmpty()) {
            Text(
                "Update Clockblock on this phone: this version can't read ${unreadable.joinToString()}.",
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error,
            )
        }
        s["last_error"].str?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button({ m.syncNow() }, enabled = !m.syncing) { Text(if (m.syncing) "Syncing…" else "Sync now") }
            OutlinedButton({ leaving = true }) { Text("Leave…") }
        }
    }
    if (leaving) {
        AlertDialog(
            onDismissRequest = { leaving = false },
            title = { Text("Leave the server?") },
            text = {
                val lost = if (m.sharing["deletions_waiting"].bool == true) {
                    "Something you deleted from the timeline has not reached the server yet: if you leave now, it stays " +
                        "there and on your other devices. "
                } else {
                    ""
                }
                val shared = if (m.historyElsewhere) {
                    "Your other devices' timeline goes from this phone; the server keeps what this phone sent. "
                } else {
                    ""
                }
                Text(lost + "Syncing stops. Your rules stay on this phone as they are. ${shared}Joining again needs a new code.")
            },
            confirmButton = {
                TextButton({
                    leaving = false
                    m.leaveServer()
                }) { Text("Leave") }
            },
            dismissButton = { TextButton({ leaving = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun Row2(label: String, value: String) {
    LabeledRow(label) { Text(value, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
}
