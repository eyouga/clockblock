// The Rust core, in this process (ADR 0033). Every screen and the
// accessibility service share one instance; it is thread-safe.

package org.clockblock.android

import android.content.Context
import android.content.Intent
import android.view.inputmethod.InputMethodManager
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import uniffi.clockblock_mobile.Core
import uniffi.clockblock_mobile.CoreException
import uniffi.clockblock_mobile.CoreListener
import java.io.File

/** A refused or failed call; `code` as in the core's `api::codes`. */
class CoreFailure(val code: Long, override val message: String) : Exception(message)

data class CoreEvent(val method: String, val params: JsonElement)

class CoreHost(context: Context) {
    private val core: Core
    private val _events = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 64)
    val events: SharedFlow<CoreEvent> = _events

    /** Listeners on the calling thread (the service enforces from here). */
    private val direct = mutableListOf<(CoreEvent) -> Unit>()

    /** Never blocked, even in focus mode or by a rule (see `essentials`). */
    val essentials: Set<String>

    init {
        essentials = essentialApps(context)
        val db = File(context.filesDir, "core.sqlite")
        core = Core.open(db.absolutePath, essentials.toList())
        core.setListener(object : CoreListener {
            override fun onEvent(method: String, paramsJson: String) {
                val e = CoreEvent(method, parseJson(paramsJson))
                _events.tryEmit(e)
                synchronized(direct) { direct.toList() }.forEach { it(e) }
            }
        })
    }

    fun listen(f: (CoreEvent) -> Unit) = synchronized(direct) { direct.add(f) }
    fun unlisten(f: (CoreEvent) -> Unit) = synchronized(direct) { direct.remove(f) }

    /** Runs a core method (blocking; call off the main thread). */
    fun call(method: String, params: JsonElement = JsonNull): JsonElement {
        try {
            return parseJson(core.call(method, if (params.isNull) "" else params.toString()))
        } catch (e: CoreException.Failed) {
            throw CoreFailure(e.code, e.reason)
        }
    }

    fun tick() = core.tick()
    fun flush() = core.flush()

    companion object {
        /**
         * This app, launchers, the system UI, settings, the phone and
         * keyboards: blocking them could lock the owner out of the phone or
         * out of clockblock itself.
         */
        fun essentialApps(context: Context): Set<String> {
            val pm = context.packageManager
            val out = mutableSetOf(
                context.packageName, "android", "com.android.systemui", "com.android.settings",
                "com.android.phone", "com.android.dialer", "com.google.android.dialer",
                "com.android.server.telecom", "com.android.emergency", "com.android.permissioncontroller",
                "com.google.android.permissioncontroller", "com.android.packageinstaller",
                "com.google.android.packageinstaller", "org.lineageos.lineageparts",
            )
            val home = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME)
            pm.queryIntentActivities(home, 0).forEach { out += it.activityInfo.packageName }
            val imm = context.getSystemService(InputMethodManager::class.java)
            imm?.inputMethodList?.forEach { out += it.packageName }
            return out
        }
    }
}
