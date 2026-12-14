package org.clockblock.android

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import org.clockblock.android.ui.AppRoot
import org.clockblock.android.ui.ClockblockTheme
import org.clockblock.android.ui.ControlCenter

class MainActivity : ComponentActivity() {
    private val model: ControlCenter by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { ClockblockTheme { AppRoot(model) } }
    }

    override fun onStart() {
        super.onStart()
        AppCatalog.refresh()
        model.refreshAll()
        model.startLive()
    }

    override fun onStop() {
        model.stopLive()
        super.onStop()
    }
}
