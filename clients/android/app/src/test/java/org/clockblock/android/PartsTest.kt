package org.clockblock.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Screens recorded in the emulator: names of views and the share they fill. */
class PartsTest {
    private val youtube = Parts.apps.getValue("com.google.android.youtube")

    private val home = mapOf("content" to 1f, "reel_time_bar" to 1f, "results" to .9f, "pivot_bar" to .05f, "watch_player" to .02f)
    private val video = mapOf("reel_time_bar" to 1f, "watch_panel" to .72f, "watch_player" to .25f)
    private val shorts = mapOf(
        "reel_time_bar" to 1f, "reel_watch_fragment_root" to .92f, "reel_recycler" to .9f,
        "reel_player_page_container" to .9f, "pivot_bar" to .08f,
    )

    private fun Map<String, Float>.shares() = { view: String -> this[view] ?: 0f }

    @Test
    fun shortsAreToldApart() {
        assertEquals("shorts", youtube.recognise(shorts.shares())?.section)
        assertNull(youtube.recognise(home.shares()))
        assertNull(youtube.recognise(video.shares()))
        // A player that is only peeking in from the side.
        assertNull(youtube.recognise((home + ("reel_recycler" to .2f)).shares()))
    }

    @Test
    fun ordinaryPagesAreFamiliar() {
        assertTrue(youtube.familiar(home.shares()))
        assertTrue(youtube.familiar(video.shares()))
        assertFalse(youtube.familiar(mapOf("aBc" to 1f).shares()))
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
}
