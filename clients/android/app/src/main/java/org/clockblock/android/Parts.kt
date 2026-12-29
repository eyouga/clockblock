// Parts of apps, such as Shorts (ADR 0045): which ones clockblock can tell
// apart, and by which views. Only names of views, never what is in them.
// `PartsService` looks; this is data and the decision, tested on recorded
// screens (PartsTest).

package org.clockblock.android

/**
 * A part, recognised when one of `views` is on screen and fills at least
 * `share` of the window: neighbours of the page in front stay in the tree.
 */
class Part(val section: String, val label: String, val views: List<String>, val share: Float = 0.6f)

/**
 * What is known of an app. `landmarks` are views of its ordinary pages: when
 * neither they nor a part show up in a new version, the names have changed.
 */
class AppParts(val parts: List<Part>, val landmarks: List<String>) {
    /** `shareOf` gives the part of the window a view fills, 0 if it isn't on screen. */
    fun recognise(shareOf: (String) -> Float): Part? =
        parts.firstOrNull { p -> p.views.any { shareOf(it) >= p.share } }

    fun familiar(shareOf: (String) -> Float): Boolean = landmarks.any { shareOf(it) > 0f }
}

object Parts {
    /** By package. The more specific of two parts comes first. */
    val apps: Map<String, AppParts> = mapOf(
        // Seen on 20.10.41. Not `reel_time_bar`: it is there on every page.
        "com.google.android.youtube" to AppParts(
            listOf(Part("shorts", "Shorts", listOf("reel_player_page_container", "reel_recycler"))),
            landmarks = listOf("pivot_bar", "watch_panel"),
        ),
    )

    fun app(target: String): String = target.substringBefore('/')

    fun section(target: String): String? = target.substringAfter('/', "").ifEmpty { null }

    /** "Shorts" for `com.google.android.youtube/shorts`; the section itself if it isn't known here. */
    fun label(target: String): String? = section(target)?.let { s ->
        apps[app(target)]?.parts?.firstOrNull { it.section == s }?.label ?: s
    }

    /** Which sections to look for in which app, of those the rules name. */
    fun wanted(sections: List<String>): Map<String, Set<String>> =
        sections.filter { app(it) in apps }.groupBy(::app, { section(it) ?: "" }).mapValues { it.value.toSet() }
}
