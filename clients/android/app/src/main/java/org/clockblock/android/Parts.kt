// Parts of apps, such as Shorts (ADR 0045): which ones clockblock can tell
// apart, and by which views. Only names of views, never what is in them.
// `PartsService` looks; this is data and the decision, tested on recorded
// screens (PartsTest).

package org.clockblock.android

import kotlin.math.abs
import kotlin.math.sign

/**
 * A part, recognised when one of `views` is on screen and fills at least
 * `share` of the window: neighbours of the page in front stay in the tree.
 * `pager` is the list that shows its videos, one page each.
 */
class Part(
    val section: String,
    val label: String,
    val views: List<String>,
    val pager: String? = null,
    val share: Float = 0.6f,
)

/**
 * Which page a list of whole pages shows, from how far it was scrolled (ADR
 * 0047). A swipe that is let go scrolls back: its distances add up to nothing.
 */
class Pages {
    /** Counted from the page it opened on; back is down again. */
    var at = 0
        private set
    private var moved = 0

    /** `page` is the height of one. True if another page is in front. */
    fun scrolled(by: Int, page: Int): Boolean {
        val before = at
        moved += by
        // Nearly there: it won't turn back any more.
        while (page > 0 && abs(moved) >= 0.9f * page) turn(moved.sign, page)
        return at != before
    }

    /** It stopped: what is left over is a distance nobody told us of. */
    fun settled(page: Int): Boolean {
        val before = at
        if (page > 0 && abs(moved) >= page / 2) turn(moved.sign, page)
        moved = 0
        return at != before
    }

    private fun turn(way: Int, page: Int) {
        at += way
        moved -= way * page
    }
}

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
            listOf(Part("shorts", "Shorts", listOf("reel_player_page_container", "reel_recycler"), "reel_recycler")),
            landmarks = listOf("pivot_bar", "watch_panel"),
        ),
    )

    fun app(target: String): String = target.substringBefore('/')

    fun section(target: String): String? = target.substringAfter('/', "").ifEmpty { null }

    /** "Shorts" for `com.google.android.youtube/shorts`; the section itself if it isn't known here. */
    fun label(target: String): String? = section(target)?.let { s ->
        apps[app(target)]?.parts?.firstOrNull { it.section == s }?.label ?: s
    }

    /** Which sections to look for in which app: those the rules name, and any where they count videos. */
    fun wanted(sections: List<String>, videoApps: List<String> = emptyList()): Map<String, Set<String>> =
        (sections + videoApps).filter { app(it) in apps }.groupBy(::app).mapValues { (_, t) -> t.mapNotNull(::section).toSet() }

    /** The list of videos of a part, by its section. */
    fun pager(app: String, section: String): String? = apps[app]?.parts?.firstOrNull { it.section == section }?.pager
}
