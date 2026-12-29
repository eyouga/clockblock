// The screen shown over a blocked app (or before a paused one): why, and
// what can be done (ADR 0031).

package org.clockblock.android

import android.Manifest
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.concurrent.thread
import kotlinx.serialization.json.JsonElement
import org.clockblock.android.ui.BypassDialog
import org.clockblock.android.ui.Camera
import org.clockblock.android.ui.ClockblockTheme
import org.clockblock.android.ui.Mirror
import org.clockblock.android.ui.Scanner

class BlockActivity : ComponentActivity() {
    private var app by mutableStateOf("")
    private var mode by mutableStateOf(BLOCK)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        read(intent)
        setContent {
            ClockblockTheme {
                BlockScreen(app, mode, ::goHome, { launch(Parts.app(app)) }, ::launch)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        read(intent)
    }

    override fun onResume() {
        super.onResume()
        Enforcement.covering = app
    }

    override fun onPause() {
        Enforcement.covering = null
        super.onPause()
    }

    private fun read(i: Intent) {
        app = i.getStringExtra(EXTRA_APP) ?: ""
        mode = i.getStringExtra(EXTRA_MODE) ?: BLOCK
    }

    private fun goHome() {
        // Only a covered part is shut: the app is still there, behind this.
        if (Parts.part(app)?.covers == true) return finish()
        startActivity(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        finish()
    }

    private fun launch(pkg: String) {
        packageManager.getLaunchIntentForPackage(pkg)?.let {
            startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
        finish()
    }

    companion object {
        const val EXTRA_APP = "app"
        const val EXTRA_MODE = "mode"
        const val BLOCK = "block"
        const val PAUSE = "pause"
    }
}

/** "Video, 1 h a day: 1 h of 1 h used. Resets in 7 h." from `explain`. */
fun explainText(e: JsonElement): String {
    val lines = e["because"].arr.map { b ->
        val name = b["name"].str ?: "A rule"
        val d = b["detail"]
        when (d["kind"].str) {
            "budget" -> {
                val limit = d["limit"].str ?: ""
                // "4 videos of 5 videos" says it twice.
                val used = (d["used"].str ?: "").substringBefore(' ')
                if (d["window"].str == "visit") {
                    "$name: $limit each time you open it. Open it again in a few minutes."
                } else {
                    "$name: $used of $limit used. Resets in ${humanDuration(d["resets_in_secs"].long ?: 0)}."
                }
            }
            "focus" -> "$name: only the apps you chose work now."
            "schedule" -> "$name: limited at this time."
            else -> "$name."
        }
    }
    val test = e["test"].takeUnless { it.isNull }?.let {
        "Test block: ends in ${leftText(it["left_secs"].long ?: 0)}. End it from Today in Clockblock."
    }
    return (listOfNotNull(test) + lines).ifEmpty { listOf("Limited by your clockblock rules.") }.joinToString("\n")
}

/** Whether the rules leave an app alone now. */
private fun isOpen(host: CoreHost, app: String): Boolean = try {
    val r = host.call("state.level", jobj("target" to jobj("kind" to "app", "platform_id" to app)))
    r["bypassed"].bool == true || levelOf(r["level"]) == Level.Allow || levelOf(r["level"]) == Level.Warn
} catch (_: Exception) {
    false
}

@Composable
private fun BlockScreen(app: String, mode: String, goHome: () -> Unit, openApp: () -> Unit, openOther: (String) -> Unit) {
    val context = LocalContext.current
    val host = remember { ClockblockApp.of(context).host }
    var why by remember(app, mode) { mutableStateOf("") }
    var task by remember(app, mode) { mutableStateOf<JsonElement?>(null) }
    var bypass by remember { mutableStateOf(false) }
    var turnedBack by remember(app, mode) { mutableStateOf(0) }
    var instead by remember(app, mode) { mutableStateOf(emptyList<String>()) }
    val name = AppCatalog.name(app)
    val pause = mode == BlockActivity.PAUSE
    // Turning back is counted, to encourage; the rest of this is over by then.
    val leave = { then: () -> Unit ->
        if (pause) {
            thread {
                try {
                    host.call("pause.leave", jobj("target" to jobj("kind" to "app", "platform_id" to app)))
                } catch (_: Exception) {
                }
            }
        }
        then()
    }

    BackHandler { leave(goHome) }
    LaunchedEffect(app, mode) {
        val e = withContext(Dispatchers.IO) {
            try {
                host.call("explain", jobj("target" to jobj("kind" to "app", "platform_id" to app)))
            } catch (_: Exception) {
                null
            }
        }
        why = e?.let(::explainText) ?: "Limited by your clockblock rules."
        turnedBack = e?.get("turned_back").int ?: 0
        instead = withContext(Dispatchers.IO) {
            Extras.instead(context).filter {
                it != Parts.app(app) && context.packageManager.getLaunchIntentForPackage(it) != null && isOpen(host, it)
            }
        }
        // It may have been lifted meanwhile: then there is nothing to do.
        task = e?.get("pause")?.takeUnless { it.isNull } ?: jobj("kind" to "wait", "secs" to 0)
    }
    val scans = pause && task["kind"].str == "scan"
    var mirror by remember(mode) {
        val on = Camera.prefs(context).getBoolean(if (pause) Camera.WHILE_WAITING else Camera.WHEN_BLOCKED, false)
        mutableStateOf(on && Camera.allowed(context))
    }
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
        Column(
            Modifier.safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(28.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            // One camera at a time, and the code needs it.
            if (mirror && !scans && (task != null || !pause)) {
                Mirror(Modifier.size(260.dp).clip(CircleShape)) { mirror = false }
            } else {
                AppCatalog.icon(app)?.let { Image(it, null, Modifier.size(72.dp)) }
            }
            Spacer(Modifier.height(20.dp))
            Text(
                if (pause) "Pause before $name" else "$name is blocked",
                style = MaterialTheme.typography.headlineMedium,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(12.dp))
            Text(
                if (!pause) why else listOfNotNull(
                    "Take a moment to decide if you really want this.", why,
                    "You turned back ${if (turnedBack == 1) "once" else "$turnedBack times"} today.".takeIf { turnedBack > 0 },
                ).joinToString("\n\n"),
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(32.dp))
            Button({ leave(goHome) }, Modifier.fillMaxWidth()) { Text(
                    when {
                        pause -> "Not now"
                        Parts.part(app)?.covers == true -> "Back to ${AppCatalog.name(Parts.app(app))}"
                        else -> "Go to the home screen"
                    },
                ) }
            for (other in instead) {
                FilledTonalButton({ leave { openOther(other) } }, Modifier.fillMaxWidth()) { Text("Open ${AppCatalog.name(other)} instead") }
            }
            if (pause) {
                task?.let { PauseTask(it, app, name, openApp) }
            } else {
                TextButton({ bypass = true }) { Text("Emergency bypass…") }
            }
        }
    }
    if (bypass) {
        BypassDialog(
            scopeText = "$name will be allowed for the time you choose. The bypass is logged with your reason.",
            targets = listOf(jobj("kind" to "app", "platform_id" to app)),
            onDismiss = { bypass = false },
            onStarted = {
                bypass = false
                openApp()
            },
            start = { params -> withContext(Dispatchers.IO) { host.call("bypass.start", params) } },
            settings = { withContext(Dispatchers.IO) { host.call("bundle.get")["current"]["settings"]["bypass"] } },
        )
    }
}

/** What a pause asks for before going on; the core says whether it is right (ADR 0048). */
@Composable
private fun PauseTask(task: JsonElement, app: String, name: String, openApp: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var error by remember(task) { mutableStateOf("") }
    val pass = { answer: String? ->
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    val target = jobj("kind" to "app", "platform_id" to app)
                    ClockblockApp.of(context).host.call("pause.pass", jobj("target" to target, "answer" to answer))
                }
                openApp()
            } catch (e: Exception) {
                error = e.message ?: "It didn't work."
            }
        }
    }
    val secs = task["secs"].long ?: 0
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        when (task["kind"].str) {
            "phrase" -> {
                val phrase = task["text"].str ?: ""
                var typed by remember(task) { mutableStateOf("") }
                Spacer(Modifier.height(12.dp))
                Text("To go on, type:", style = MaterialTheme.typography.bodyMedium)
                Text("“$phrase”", style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
                OutlinedTextField(
                    typed,
                    // Typed, not pasted: keyboards add a word at a time.
                    {
                        if (it.length - typed.length <= LONGEST_WORD) typed = it
                        error = ""
                    },
                    Modifier.fillMaxWidth(),
                    isError = error.isNotEmpty(),
                    supportingText = if (error.isEmpty()) null else ({ Text(error) }),
                )
                OutlinedButton({ pass(typed) }, Modifier.fillMaxWidth(), enabled = typed.isNotBlank()) { Text("Continue to $name") }
            }
            "scan" -> {
                var waits by remember(task) { mutableStateOf(!Camera.here(context)) }
                var allowed by remember { mutableStateOf(Camera.allowed(context)) }
                val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
                    allowed = it
                    if (!it) waits = true
                }
                if (waits) {
                    Wait(secs, name) { pass(null) }
                } else {
                    val label = task["label"].str?.takeIf { it.isNotBlank() }
                    Spacer(Modifier.height(12.dp))
                    Text(if (label != null) "To go on, scan: $label" else "To go on, scan your code.", style = MaterialTheme.typography.titleMedium)
                    if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error, textAlign = TextAlign.Center)
                    if (allowed) {
                        Scanner(Modifier.fillMaxWidth().height(280.dp).clip(RoundedCornerShape(16.dp)), { waits = true }) { pass(it) }
                    } else {
                        OutlinedButton({ ask.launch(Manifest.permission.CAMERA) }, Modifier.fillMaxWidth()) { Text("Allow the camera") }
                    }
                    TextButton({ waits = true }) { Text("Can't scan it? Wait ${humanDuration(secs)}") }
                }
            }
            else -> Wait(secs, name) { pass(null) }
        }
    }
}

private const val LONGEST_WORD = 20

@Composable
private fun Wait(secs: Long, name: String, done: () -> Unit) {
    var left by remember(secs) { mutableLongStateOf(secs) }
    LaunchedEffect(secs) {
        while (left > 0) {
            delay(1000)
            left -= 1
        }
    }
    OutlinedButton(done, Modifier.fillMaxWidth(), enabled = left <= 0) {
        Text(if (left > 0) "Continue ($left)" else "Continue to $name")
    }
}
