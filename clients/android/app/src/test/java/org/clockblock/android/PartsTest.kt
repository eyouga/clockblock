package org.clockblock.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Screens recorded in the emulator: names of views and the share they fill. */
class PartsTest {
    private val youtube = Parts.apps.getValue("com.google.android.youtube")

    private val home = mapOf(
        "content" to 1f, "reel_time_bar" to 1f, "results" to .84f, "youtube_logo" to .02f, "pivot_bar" to .05f, "watch_player" to .02f,
    )
    private val search = mapOf("results" to .84f, "search_box" to .03f, "pivot_bar" to .05f)
    private val video = mapOf("reel_time_bar" to 1f, "watch_panel" to .72f, "watch_player" to .25f)
    private val shorts = mapOf(
        "reel_time_bar" to 1f, "reel_watch_fragment_root" to .92f, "reel_recycler" to .9f,
        "reel_player_page_container" to .9f, "pivot_bar" to .08f,
    )

    private fun Map<String, Float>.on(tab: Int? = 0, list: Int = 1) = object : Screen {
        override fun share(view: String) = this@on[view] ?: 0f
        override fun which(view: String) = list
        override val tab = tab
    }

    private fun see(s: Screen, vararg named: String, known: MutableMap<String, Int> = mutableMapOf()) =
        youtube.recognise(s, named.toSet(), known)?.section

    @Test
    fun shortsAreToldApart() {
        assertEquals("shorts", see(shorts.on(1)))
        // From the search results, "Home" stays marked.
        assertEquals("shorts", see(shorts.on(0), "home"))
        assertNull(see(home.on()))
        assertNull(see(video.on(null)))
        // A player that is only peeking in from the side.
        assertNull(see((home + ("reel_recycler" to .2f)).on()))
    }

    @Test
    fun theHomeFeedIsNotAnyList() {
        assertEquals("home", see(home.on(), "home"))
        assertNull("subscriptions", see(home.on(2), "home"))
        assertNull("search results", see(search.on(), "home"))
        assertNull("no rule names it", see(home.on(), "shorts"))
        // Scrolled down, the bar at the top is gone; the list is the same.
        val known = mutableMapOf<String, Int>()
        val scrolled = home - "youtube_logo"
        assertNull(see(scrolled.on(list = 7), "home", known = known))
        assertEquals("home", see(home.on(list = 7), "home", known = known))
        assertEquals("home", see(scrolled.on(list = 7), "home", known = known))
        assertNull(see(search.on(list = 8), "home", known = known))
    }

    @Test
    fun aCoverLeavesTheSmallPlayerFree() {
        val feed = Box(0, 189, 1080, 2211)
        val player = Box(540, 1801, 1059, 2235)
        val left = feed - player
        assertEquals(listOf(Box(0, 189, 1080, 1801), Box(0, 1801, 540, 2211), Box(1059, 1801, 1080, 2211)), left)
        assertEquals(feed.area - 519 * 410, left.sumOf { it.area })
        assertEquals(listOf(feed), feed - Box(0, 2211, 1080, 2337))
        assertEquals(emptyList<Box>(), player - Box(0, 0, 1080, 2400))
    }

    @Test
    fun theTabOfAPartIsTheOneThatOpenedIt() {
        // Started on Home, then a press on Shorts; it shows a moment later.
        val t = TabLearner()
        assertNull(t.saw(1_000, 0, false))
        assertNull(t.saw(5_000, 1, false))
        assertEquals(1, t.saw(5_300, 1, true))
        assertNull(t.saw(9_000, 1, true))
        // From the search results: "Home" was marked all along.
        val s = TabLearner()
        assertNull(s.saw(1_000, 0, false))
        assertNull(s.saw(1_200, 0, true))
        // Opened by a link: nothing is known of before.
        assertNull(TabLearner().saw(1_000, 1, true))
    }

    @Test
    fun ordinaryPagesAreFamiliar() {
        assertTrue(youtube.familiar(home.on()))
        assertTrue(youtube.familiar(video.on()))
        assertFalse(youtube.familiar(mapOf("aBc" to 1f).on()))
    }

    @Test
    fun onlyWhatRulesNameIsWanted() {
        assertEquals(
            mapOf("com.google.android.youtube" to setOf("shorts")),
            Parts.wanted(listOf("com.google.android.youtube/shorts", "com.example.app/feed")),
        )
        assertEquals("Shorts", Parts.label("com.google.android.youtube/shorts"))
        assertNull(Parts.label("com.google.android.youtube"))
    }

    @Test
    fun aVideoAppIsWatchedWithoutNamingItsParts() {
        val app = "com.google.android.youtube"
        assertEquals(mapOf(app to emptySet<String>()), Parts.wanted(emptyList(), listOf(app, "com.example.app")))
        assertEquals("reel_recycler", Parts.pager(app, "shorts"))
        assertNull(Parts.pager(app, "feed"))
    }

    /** Distances as YouTube sent them in the emulator, on a page of 2148. */
    @Test
    fun anotherPageIsTheOneScrolledTo() {
        val p = Pages()
        fun swipe(vararg by: Int) = by.map { p.scrolled(it, 2148) }.any { it }
        assertTrue(swipe(300, 900, 800, 148))
        assertEquals(1, p.at)
        assertFalse(p.settled(2148))
        // Let go too early: it goes back by itself.
        assertFalse(swipe(400, 200, -350, -250))
        assertFalse(p.settled(2148))
        assertEquals(1, p.at)
        // Two in one go, then one back.
        assertTrue(swipe(2148, 2148))
        assertEquals(3, p.at)
        assertTrue(swipe(-1000, -1148))
        assertEquals(2, p.at)
        // Some of the distance was never told, or a page's height isn't known.
        assertFalse(swipe(1500))
        assertTrue(p.settled(2148))
        assertEquals(3, p.at)
        assertFalse(p.scrolled(5000, 0))
    }

    @Test
    fun limitsOfVideos() {
        assertEquals(10L, videosOf("10 videos"))
        assertEquals(1L, videosOf("1 video"))
        assertNull(videosOf("30m"))
        assertNull(videosOf(""))
    }
}
