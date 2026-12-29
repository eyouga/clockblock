package org.clockblock.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ExtrasTest {
    private fun status(vararg budgets: String) = parseJson("""{"budgets": [${budgets.joinToString()}]}""")
    private fun time(used: Int, counting: Boolean = true) =
        """{"counting": $counting, "used_secs": $used, "limit_secs": 1800}"""
    private fun videos(used: Int) = """{"counting": true, "used_secs": 0, "limit_secs": 0, "videos": {"used": $used, "limit": 10}}"""

    @Test
    fun theCounterShowsTheBudgetClosestToItsEnd() {
        assertNull(counter(status(), true))
        assertNull(counter(status(time(1700, counting = false)), true))
        assertEquals("25 min left" to false, counter(status(time(300)), true))
        assertNull(counter(status(time(300)), false))
        assertEquals("5 min left" to false, counter(status(time(1500), videos(2)), false))
        assertEquals("1 more video" to false, counter(status(time(1500), videos(9)), false))
        assertEquals("Last video" to false, counter(status(videos(10)), false))
        assertEquals("40 s left" to true, counter(status(time(1760)), false))
        assertEquals("Time is up" to true, counter(status(time(1800)), false))
    }

    @Test
    fun longUseIsToldOnceForEveryStretch() {
        val u = LongUse()
        val min = 60_000L
        assertNull(u.saw(0, "a", 15))
        assertNull(u.saw(14 * min, "a", 15))
        assertEquals(15L, u.saw(15 * min, "a", 15))
        assertNull(u.saw(16 * min, "a", 15))
        assertEquals(30L, u.saw(30 * min, "a", 15))
        // Another app, or the screen off, is a break.
        assertNull(u.saw(31 * min, null, 15))
        assertNull(u.saw(32 * min, "a", 15))
        assertNull(u.saw(46 * min, "a", 15))
        assertEquals(15L, u.saw(47 * min, "a", 15))
        assertNull(u.saw(99 * min, "a", 0))
    }
}
