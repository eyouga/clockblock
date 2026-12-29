// Installed apps: names and icons for package ids, and the launchable list.

package org.clockblock.android

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.graphics.drawable.toBitmap
import java.util.concurrent.ConcurrentHashMap

object AppCatalog {
    data class App(val id: String, val name: String)

    private lateinit var pm: PackageManager
    private val names = ConcurrentHashMap<String, String>()
    private val icons = ConcurrentHashMap<String, Any>() // ImageBitmap, or NONE
    private val NONE = Any()

    /** What your other devices call the apps they have (`timeline.get`, `screentime.get`). */
    @Volatile var told: Map<String, String> = emptyMap()
    @Volatile private var launchable: List<App>? = null

    fun init(context: Context) {
        pm = context.applicationContext.packageManager
    }

    /** "YouTube", or "YouTube: Shorts" for a part of it (ADR 0045). */
    fun name(id: String): String {
        val app = Parts.app(id)
        val name = nameHere(app).let { if (it == app) told[app] ?: app else it }
        return Parts.label(id)?.let { if (name == app) told[id] ?: "$name: $it" else "$name: $it" } ?: name
    }

    private fun nameHere(id: String): String = names.getOrPut(id) {
        try {
            pm.getApplicationLabel(pm.getApplicationInfo(id, 0)).toString()
        } catch (_: PackageManager.NameNotFoundException) {
            // Not installed (an app from a premade category, another phone's):
            // its id is clearer than a guess ("com.instagram.android", not "Android").
            id
        }
    }

    fun icon(id: String): ImageBitmap? {
        val app = Parts.app(id)
        val cached = icons.getOrPut(app) {
            try {
                pm.getApplicationIcon(app).toBitmap(96, 96).asImageBitmap()
            } catch (_: Exception) {
                NONE
            }
        }
        return cached as? ImageBitmap
    }

    /** Apps with a launcher icon, by name. */
    fun installed(): List<App> = launchable ?: run {
        val i = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        pm.queryIntentActivities(i, 0)
            .map { it.activityInfo.packageName }
            .distinct()
            .map { App(it, name(it)) }
            .sortedBy { it.name.lowercase() }
            .also { launchable = it }
    }

    fun refresh() {
        launchable = null
        names.clear()
    }
}
