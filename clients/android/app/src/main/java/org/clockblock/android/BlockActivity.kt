// The screen shown over a blocked app (or before a paused one): why, and
// what can be done (ADR 0031).

package org.clockblock.android

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.clockblock.android.ui.BypassDialog
import org.clockblock.android.ui.ClockblockTheme

class BlockActivity : ComponentActivity() {
    private var app by mutableStateOf("")
    private var mode by mutableStateOf(BLOCK)
    private var seconds by mutableIntStateOf(0)
    private var levelKey = ""

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        read(intent)
        setContent {
            ClockblockTheme {
                BlockScreen(app, mode, seconds, ::goHome, ::continueToApp, ::bypassed)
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
        seconds = i.getIntExtra(EXTRA_SECONDS, 0)
        levelKey = i.getStringExtra(EXTRA_LEVEL) ?: ""
    }

    private fun goHome() {
        startActivity(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        finish()
    }

    private fun launchApp() {
        packageManager.getLaunchIntentForPackage(Parts.app(app))?.let {
            startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
        finish()
    }

    private fun continueToApp() {
        Enforcement.passed[app] = levelKey
        launchApp()
    }

    private fun bypassed() = launchApp()

    companion object {
        const val EXTRA_APP = "app"
        const val EXTRA_MODE = "mode"
        const val EXTRA_SECONDS = "seconds"
        const val EXTRA_LEVEL = "level"
        const val BLOCK = "block"
        const val PAUSE = "pause"
    }
}

/** "Video, 1 h a day: 1 h of 1 h used. Resets in 7 h." from `explain`. */
fun explainText(e: kotlinx.serialization.json.JsonElement): String {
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

@Composable
private fun BlockScreen(
    app: String,
    mode: String,
    seconds: Int,
    goHome: () -> Unit,
    continueToApp: () -> Unit,
    bypassed: () -> Unit,
) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val host = remember { ClockblockApp.of(context).host }
    var why by remember(app) { mutableStateOf("") }
    var left by remember(app, mode) { mutableIntStateOf(maxOf(seconds, 1)) }
    var bypass by remember { mutableStateOf(false) }
    val name = AppCatalog.name(app)
    val pause = mode == BlockActivity.PAUSE

    BackHandler { goHome() }
    LaunchedEffect(app) {
        why = withContext(Dispatchers.IO) {
            try {
                explainText(host.call("explain", jobj("target" to jobj("kind" to "app", "platform_id" to app))))
            } catch (_: Exception) {
                "Limited by your clockblock rules."
            }
        }
    }
    if (pause) {
        LaunchedEffect(app, seconds) {
            while (left > 0) {
                delay(1000)
                left -= 1
            }
        }
    }
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
        Column(
            Modifier.safeDrawingPadding().padding(28.dp).fillMaxSize(),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            AppCatalog.icon(app)?.let { Image(it, null, Modifier.size(72.dp)) }
            Spacer(Modifier.height(20.dp))
            Text(
                if (pause) "Pause before $name" else "$name is blocked",
                style = MaterialTheme.typography.headlineMedium,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(12.dp))
            Text(
                if (pause) "Take a moment to decide if you really want this.\n\n$why" else why,
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(32.dp))
            Button(goHome, Modifier.fillMaxWidth()) { Text(if (pause) "Not now" else "Go to the home screen") }
            if (pause) {
                OutlinedButton(continueToApp, Modifier.fillMaxWidth(), enabled = left <= 0) {
                    Text(if (left > 0) "Continue ($left)" else "Continue to $name")
                }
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
                bypassed()
            },
            start = { params -> withContext(Dispatchers.IO) { host.call("bypass.start", params) } },
            settings = { withContext(Dispatchers.IO) { host.call("bundle.get")["current"]["settings"]["bypass"] } },
        )
    }
}
