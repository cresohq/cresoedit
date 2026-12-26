package dev.creso.edit.logic

import dev.creso.edit.api.AccountUsage
import dev.creso.edit.api.UsageLimit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class UsageTest {
    private val times = timesAt("2026-12-21T10:00")
    private val now = times.nowSecs()
    private val limit = UsageLimit("5h Window", "5h", 61.6, now + 8040)

    @Test
    fun colorsChangeAt70And90Percent() {
        val levels = listOf(0.0, 69.9, 70.0, 89.9, 90.0, 100.0).map(Usage::level)
        assertEquals(
            listOf(
                UsageLevel.Ok, UsageLevel.Ok, UsageLevel.Warn,
                UsageLevel.Warn, UsageLevel.Danger, UsageLevel.Danger,
            ),
            levels,
        )
    }

    @Test
    fun countdownsUseTheDesktopsFormat() {
        val texts = listOf(30, 45 * 60, 7200, 8040, 86400, 3 * 86400 + 6 * 3600, -5)
            .map { Usage.countdown(now + it, now) }
        assertEquals(listOf("now", "45m", "2h", "2h 14m", "1d", "3d 6h", "now"), texts)
    }

    @Test
    fun theFiveHourLimitIsAlwaysTheHeadline() {
        assertEquals(limit, Usage.headline(listOf(UsageLimit(shortLabel = "7d", usedPercent = 100.0), limit)))
    }

    @Test
    fun withoutAFiveHourLimitAFullerOneTakesOverFrom70Percent() {
        fun headline(month: Double, week: Double) = Usage.headline(
            listOf(UsageLimit(shortLabel = "Monthly", usedPercent = month), UsageLimit(shortLabel = "7d", usedPercent = week)),
        )?.shortLabel
        assertEquals("Monthly", headline(10.0, 69.9))
        assertEquals("7d", headline(10.0, 70.0))
        assertEquals("Monthly", headline(95.0, 80.0))
        assertEquals("Monthly", headline(80.0, 80.0))
        assertNull(Usage.headline(emptyList()))
    }

    @Test
    fun aWindowIsEmptyAgainOnceItsResetHasPassed() {
        assertEquals(limit, Usage.current(limit, now))
        assertEquals(62, Usage.percent(limit))
        assertEquals(0, Usage.percent(Usage.current(limit, now + 8040)))
    }

    @Test
    fun theResetShowsTheTimeAndTheDayWhenItIsNotToday() {
        assertEquals("Resets in 2h 14m · 12:14", Usage.resetText(limit, times))
        assertEquals("Resets in 2d · Wed, Dec 23 10:00", Usage.resetText(limit.copy(resetsAt = now + 2 * 86400), times))
        assertEquals("Resets now · 10:00", Usage.resetText(limit.copy(resetsAt = now), times))
        assertNull(Usage.resetText(limit.copy(resetsAt = null), times))
    }

    @Test
    fun agesAreRoundedDown() {
        assertEquals(
            listOf(null, "Updated just now", "Updated 2 min ago", "Updated 2 h ago"),
            listOf(null, 5L, 130L, 7300L).map(Usage::ageText),
        )
    }

    @Test
    fun accountsWithoutLimitsSayWhy() {
        val account = AccountUsage(problem = "no_data")
        assertEquals("No usage data", Usage.note(account))
        assertEquals("Not signed in", Usage.note(account.copy(problem = "not_signed_in")))
        assertEquals("Reading…", Usage.note(account.copy(refreshing = true)))
        assertNull(Usage.note(account.copy(limits = listOf(limit))))
    }
}
