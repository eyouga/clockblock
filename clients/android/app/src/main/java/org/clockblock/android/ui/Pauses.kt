// What a pause asks for (ADR 0048): choosing it for a rule, and the camera
// on this phone.

package org.clockblock.android.ui

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import org.clockblock.android.ClockblockApp
import org.clockblock.android.JB
import org.clockblock.android.arr
import org.clockblock.android.get
import org.clockblock.android.isNull
import org.clockblock.android.jobj
import org.clockblock.android.long
import org.clockblock.android.str
import org.clockblock.android.with

private fun wait(ms: Long) = jobj("kind" to "delay", "ms" to ms)

val aMinute = wait(60_000)

/** The sentence of a rule that names none, as model/src/level.rs has it. */
private const val DEFAULT_PHRASE = "I want to spend my time on this now."

/** `friction` of a level: wait, type or scan. */
@Composable
fun PausePicker(friction: JsonElement, set: (JsonElement) -> Unit) {
    var scanning by remember { mutableStateOf(false) }
    val ms = friction["ms"].long ?: 0
    val kind = when (friction["kind"].str) {
        "delay" -> "wait $ms"
        "confirm" -> "wait 0"
        else -> friction["kind"].str ?: ""
    }
    val waits = (listOf(0L, 10_000, 30_000, 60_000, 180_000, 300_000) + ms).distinct().sorted()
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Choice(
            "To go on", kind,
            waits.map { "wait $it" to if (it == 0L) "Only press Continue" else "Wait ${humanWait(it)}" } +
                listOf("type_phrase" to "Type a sentence", "scan" to "Scan a code"),
        ) {
            when {
                it == "type_phrase" -> if (kind != it) set(jobj("kind" to it))
                it == "scan" -> scanning = true
                it == "wait 0" -> set(jobj("kind" to "confirm"))
                else -> set(wait(it.substringAfter(' ').toLong()))
            }
        }
        when (kind) {
            "type_phrase" -> OutlinedTextField(
                friction["text"].str ?: "",
                { set(if (it.isBlank()) jobj("kind" to "type_phrase") else friction.with("text", JsonPrimitive(it.take(300)))) },
                Modifier.fillMaxWidth(),
                label = { Text("Sentence") },
                placeholder = { Text(DEFAULT_PHRASE) },
            )
            "scan" -> LabeledRow(friction["label"].str?.takeIf { it.isNotBlank() } ?: "Your code") {
                TextButton({ scanning = true }) { Text("Another…") }
            }
        }
    }
    if (scanning) {
        CodeDialog({ scanning = false }) {
            scanning = false
            set(it)
        }
    }
}

private fun humanWait(ms: Long) = if (ms < 60_000) "${ms / 1000} s" else if (ms == 60_000L) "a minute" else "${ms / 60_000} min"

/** Teaches a code: any QR code or barcode, best on something in another room. */
@Composable
private fun CodeDialog(close: () -> Unit, chosen: (JsonElement) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var allowed by remember { mutableStateOf(Camera.allowed(context)) }
    var code by remember { mutableStateOf<String?>(null) }
    var label by remember { mutableStateOf("") }
    var error by remember { mutableStateOf("") }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        allowed = it
        if (!it) error = "Without the camera no code can be scanned."
    }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(if (code == null) "Scan a code" else "Code found") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                when {
                    code != null -> {
                        Text("What is it on, or where? The pause will ask for it by this name.")
                        OutlinedTextField(label, { label = it.take(60) }, Modifier.fillMaxWidth(), placeholder = { Text("The shampoo") })
                    }
                    allowed -> {
                        Text("Any QR code or barcode. Best is one you have to get up for: on the shampoo, or a book in another room.")
                        Scanner(
                            Modifier.fillMaxWidth().height(260.dp).clip(RoundedCornerShape(16.dp)),
                            { error = "The camera can't be used right now." },
                        ) { text ->
                            scope.launch {
                                try {
                                    code = withContext(Dispatchers.IO) {
                                        ClockblockApp.of(context).host.call("pause.code", jobj("text" to text))["code"].str
                                    }
                                } catch (e: Exception) {
                                    error = e.message ?: "This code can't be used."
                                }
                            }
                        }
                    }
                    else -> {
                        Text("Clockblock needs the camera to read a code. It keeps no picture.")
                        OutlinedButton({ ask.launch(Manifest.permission.CAMERA) }) { Text("Allow the camera") }
                    }
                }
                if (error.isNotEmpty() && code == null) Secondary(error)
            }
        },
        confirmButton = {
            if (code != null) TextButton({ chosen(jobj("kind" to "scan", "code" to code, "label" to label.trim())) }) { Text("Use it") }
        },
        dismissButton = { TextButton(close) { Text("Cancel") } },
    )
}

/**
 * The pause of a budget that warns, pauses, then blocks: the `default` steps,
 * or the same with another pause. Null for other steps.
 */
fun pauseOf(levels: JsonElement): JsonElement? {
    if (levels.isNull || levels.str == "default") return aMinute
    val s = levels.arr
    if (s.size != 3) return null
    val pause = s[1]["level"]["friction"].takeUnless { it.isNull } ?: return null
    return pause.takeIf { levels == stepsWith(it) }
}

fun levelsWith(pause: JsonElement): JsonElement = if (pause == aMinute) JsonPrimitive("default") else stepsWith(pause)

private fun stepsWith(pause: JsonElement) = JsonArray(
    listOf(
        jobj("percent" to 80, "level" to "warn"),
        jobj("percent" to 100, "level" to jobj("friction" to pause)),
        jobj("percent" to 100, "plus" to "1m", "level" to "block"),
    ),
)

/** Pauses in the settings: how long they leave you alone, and the camera on this phone. */
@Composable
fun PausesSection(pause: JB) {
    val context = LocalContext.current
    val kept = remember { Camera.prefs(context) }
    var waiting by remember { mutableStateOf(kept.getBoolean(Camera.WHILE_WAITING, false)) }
    var blocked by remember { mutableStateOf(kept.getBoolean(Camera.WHEN_BLOCKED, false)) }
    var allowed by remember { mutableStateOf(Camera.allowed(context)) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed = it }
    val turn = { key: String, on: Boolean ->
        kept.edit().putBoolean(key, on).apply()
        if (on && !allowed) ask.launch(Manifest.permission.CAMERA)
    }
    SectionCard(
        "Pauses",
        footer = "The camera shows you to yourself, on this phone only. It is a live picture: nothing is recorded, stored or sent, " +
            "and it closes with the screen. A plain countdown takes its place if the camera is busy.",
    ) {
        DurationField("Ask again after", pause.seconds("lasts", 900), { pause.setSeconds("lasts", it.coerceIn(60, 86_400)) })
        if (Camera.here(context)) {
            HorizontalDivider()
            SwitchRow("Show me the camera while I wait", waiting) {
                waiting = it
                turn(Camera.WHILE_WAITING, it)
            }
            SwitchRow("Show me the camera when something is blocked", blocked) {
                blocked = it
                turn(Camera.WHEN_BLOCKED, it)
            }
            if ((waiting || blocked) && !allowed) Secondary("Clockblock may not use the camera yet: allow it in Android's settings for the app.")
        }
    }
}
