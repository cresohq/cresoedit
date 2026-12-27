package dev.creso.edit.logic

import kotlinx.datetime.LocalTime
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Instant

class TimesTest {
    @Test
    fun messagesOfTodayShowOnlyTheTime() {
        val times = timesAt("2026-12-19T15:00")
        assertEquals("09:05", times.message(secs("2026-12-19T09:05")))
        assertEquals("Yesterday 14:32", times.message(secs("2026-12-18T14:32")))
        assertEquals("Dec 3 14:32", times.message(secs("2026-12-03T14:32")))
        assertEquals("Dec 3, 2025 14:32", times.message(secs("2025-12-03T14:32")))
    }

    @Test
    fun messagesWithoutATimeGetNoLabel() {
        val times = timesAt("2026-12-19T15:00")
        assertEquals("", times.message(null))
        assertEquals("", times.message(0))
    }

    @Test
    fun phonesWith12HoursShowAmAndPm() {
        val times = timesAt("2026-12-19T15:00", hour24 = false)
        assertEquals("12:05 AM", times.clock(secs("2026-12-19T00:05")))
        assertEquals("12:05 PM", times.clock(secs("2026-12-19T12:05")))
        assertEquals("9:36 PM", times.clock(secs("2026-12-19T21:36")))
    }

    @Test
    fun daysNearTodayUseWords() {
        val times = timesAt("2026-12-14T10:00")
        assertEquals("Today 15:05", times.day(secs("2026-12-14T15:05")))
        assertEquals("Tomorrow 08:00", times.day(secs("2026-12-15T08:00")))
        assertEquals("Yesterday 08:00", times.day(secs("2026-12-13T08:00")))
        assertEquals("Sun, Dec 20 00:30", times.day(secs("2026-12-20T00:30")))
        assertEquals("Mon, Jan 4, 2027 08:00", times.day(secs("2027-01-04T08:00")))
    }

    @Test
    fun elapsedTimeUsesMinutesAndHours() {
        val times = timesAt("2026-12-14T10:00")
        assertEquals("0m", times.elapsed(secs("2026-12-14T10:01")))
        assertEquals("12m", times.elapsed(secs("2026-12-14T09:48")))
        assertEquals("2h 5m", times.elapsed(secs("2026-12-14T07:55")))
    }

    @Test
    fun planningStartsOneMinuteAheadAndWrapsPastMidnight() {
        assertEquals(LocalTime(9, 6), timesAt("2026-12-11T09:05:30").defaultPlanTime())
        assertEquals(LocalTime(0, 0), timesAt("2026-12-11T23:59:10").defaultPlanTime())
    }

    @Test
    fun aTimeStillAheadMeansTodayOtherwiseTomorrow() {
        val times = timesAt("2026-12-11T18:30:15")
        assertEquals(secs("2026-12-11T18:45"), times.nextOccurrence(LocalTime(18, 45)))
        assertEquals(secs("2026-12-12T09:00"), times.nextOccurrence(LocalTime(9, 0)))
        // The current minute has already started, so it means tomorrow, like the desktop.
        assertEquals(secs("2026-12-12T18:30"), times.nextOccurrence(LocalTime(18, 30)))
    }

    @Test
    fun theHourRepeatedInAutumnKeepsTheDelay() {
        for (now in listOf("2026-10-25T02:10:00+01:00", "2026-10-25T02:10:00+02:00", "2026-10-25T02:59:00+02:00")) {
            val at = Instant.parse(now)
            val times = timesAt(at)
            assertEquals(at.epochSeconds + 60, times.nextOccurrence(times.defaultPlanTime()), now)
        }
    }

    @Test
    fun aTimeSkippedInSpringComesOnTheNextDay() {
        val noon = timesAt(Instant.parse("2026-03-28T12:00:00+01:00"))
        assertEquals(Instant.parse("2026-03-30T02:30:00+02:00").epochSeconds, noon.nextOccurrence(LocalTime(2, 30)))
        val before = Instant.parse("2026-03-29T01:59:00+01:00")
        val times = timesAt(before)
        assertEquals(before.epochSeconds + 60, times.nextOccurrence(times.defaultPlanTime()))
    }

    @Test
    fun timesInTheZoneOfTheComputer() {
        val times = timesAt("2026-12-14T10:00")
        assertEquals("Today 17:00", times.inZone("Asia/Tokyo").day(secs("2026-12-14T09:00")))
        assertEquals("Today 09:00", times.inZone("Not/AZone").day(secs("2026-12-14T09:00")))
        assertEquals("Today 09:00", times.inZone(null).day(secs("2026-12-14T09:00")))
        assertEquals("Today 17:00", times.inZone(null, 9 * 3600).day(secs("2026-12-14T09:00")))
        assertEquals("Today 17:00", times.inZone("Not/AZone", 9 * 3600).day(secs("2026-12-14T09:00")))
    }

    @Test
    fun aZoneIsNamedOnlyWhenItsClockDiffers() {
        val times = timesAt("2026-12-14T10:00")
        assertEquals(null, times.otherZone("Europe/Berlin"))
        assertEquals(null, times.otherZone("Europe/Paris"), "the same clock")
        assertEquals("Africa/Algiers", times.otherZone("Africa/Algiers"), "another summer")
        assertEquals("Asia/Tokyo", times.otherZone("Asia/Tokyo"))
        assertEquals("Not/AZone", times.otherZone("Not/AZone"))
        assertEquals(null, times.otherZone(null, 3600))
        assertEquals("UTC-03:30", times.otherZone(null, -12600))
        assertEquals("UTC", times.otherZone(null, 0))
        assertEquals(null, times.otherZone(null))
    }
}
