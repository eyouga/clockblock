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
 *
 * Where several pages use the same views, `beside` names one that only this
 * page shows as well, and `tab` which tab is chosen, counted from 0.
 *
 * `covers`: it shares the screen with the rest of the app, so it is covered
 * instead of left (ADR 0049), and only looked for if a rule names it.
 */
class Part(
    val section: String,
    val label: String,
    val views: List<String>,
    val pager: String? = null,
    val share: Float = 0.6f,
    val beside: String? = null,
    val tab: Int? = null,
    val covers: Boolean = false,
)

/** What `PartsService` sees of an app, by names of views. */
interface Screen {
    /** The part of the window a view fills, 0 if it isn't on screen. */
    fun share(view: String): Float

    /** Which view it is: the same number for as long as it is the same one. */
    fun which(view: String): Int

    /** Which of the app's tabs is chosen, counted from 0. */
    val tab: Int?
}

/** A place on the screen, in pixels. */
data class Box(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    val width get() = right - left
    val height get() = bottom - top
    val area get() = if (width > 0 && height > 0) width * height else 0

    /** What is left without `hole`: up to four boxes, the full-width ones first. */
    operator fun minus(hole: Box): List<Box> {
        val h = Box(maxOf(left, hole.left), maxOf(top, hole.top), minOf(right, hole.right), minOf(bottom, hole.bottom))
        if (h.area == 0) return listOf(this)
        return listOf(
            Box(left, top, right, h.top), Box(left, h.bottom, right, bottom),
            Box(left, h.top, h.left, h.bottom), Box(h.right, h.top, right, h.bottom),
        ).filter { it.area > 0 }
    }
}

/**
 * Learns which tab opens a part. The marked tab alone doesn't tell: a Short
 * opened from the search results leaves "Home" marked. So it has to change
 * as the part comes up.
 */
class TabLearner {
    private var tab: Int? = null
    private var changedAt = 0L

    /** The tab that opened what is in front, if one just did. */
    fun saw(now: Long, tab: Int?, inPart: Boolean): Int? {
        if (tab != null && tab != this.tab) {
            // The first one seen may have been chosen long ago.
            changedAt = if (this.tab == null) 0 else now
            this.tab = tab
        }
        return tab?.takeIf { inPart && changedAt > 0 && now - changedAt <= OPENS_WITHIN_MS }
    }

    private companion object {
        const val OPENS_WITHIN_MS = 1_500L
    }
}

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
 * `tabs` is the bar with the app's tabs, `over` what floats over its pages.
 */
class AppParts(
    val parts: List<Part>,
    val landmarks: List<String>,
    val tabs: String? = null,
    val over: List<String> = emptyList(),
) {
    /**
     * `named`: the sections a rule names. `known` keeps, by section, which
     * view was recognised by what is beside it: that may scroll away.
     */
    fun recognise(screen: Screen, named: Set<String>, known: MutableMap<String, Int>): Part? = parts.firstOrNull { p ->
        if (p.covers && p.section !in named || p.tab != null && screen.tab != p.tab) return@firstOrNull false
        val view = p.views.firstOrNull { screen.share(it) >= p.share } ?: return@firstOrNull false
        if (p.beside == null) return@firstOrNull true
        if (screen.share(p.beside) > 0f) known[p.section] = screen.which(view)
        known[p.section] == screen.which(view)
    }

    fun familiar(screen: Screen): Boolean = landmarks.any { screen.share(it) > 0f }
}

object Parts {
    /** By package. The more specific of two parts comes first. */
    val apps: Map<String, AppParts> = mapOf(
        // Seen on 20.10.41. Not `reel_time_bar`: it is there on every page.
        // Search results and channels are `results` as well, under any tab.
        "com.google.android.youtube" to AppParts(
            listOf(
                Part("shorts", "Shorts", listOf("reel_player_page_container", "reel_recycler"), "reel_recycler"),
                Part("home", "Home feed", listOf("results"), beside = "youtube_logo", tab = 0, covers = true),
            ),
            landmarks = listOf("pivot_bar", "watch_panel"),
            tabs = "pivot_bar",
            // The small player.
            over = listOf("watch_player", "watch_while_time_bar_view"),
        ),
    )

    fun app(target: String): String = target.substringBefore('/')

    fun section(target: String): String? = target.substringAfter('/', "").ifEmpty { null }

    /** What is known of `com.google.android.youtube/shorts`. */
    fun part(target: String): Part? = section(target)?.let { s -> apps[app(target)]?.parts?.firstOrNull { it.section == s } }

    /** "Shorts" for `com.google.android.youtube/shorts`; the section itself if it isn't known here. */
    fun label(target: String): String? = section(target)?.let { part(target)?.label ?: it }

    /** Which sections to look for in which app: those the rules name, and any where they count videos. */
    fun wanted(sections: List<String>, videoApps: List<String> = emptyList()): Map<String, Set<String>> =
        (sections + videoApps).filter { app(it) in apps }.groupBy(::app).mapValues { (_, t) -> t.mapNotNull(::section).toSet() }

    /** The list of videos of a part, by its section. */
    fun pager(app: String, section: String): String? = part("$app/$section")?.pager
}
