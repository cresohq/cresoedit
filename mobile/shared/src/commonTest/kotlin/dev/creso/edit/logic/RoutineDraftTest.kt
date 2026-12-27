package dev.creso.edit.logic

import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.RoutineDetails
import dev.creso.edit.api.RoutineSchedule
import dev.creso.edit.api.Thinking
import kotlinx.datetime.DayOfWeek
import kotlinx.datetime.LocalDate
import kotlinx.datetime.LocalTime
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue

class RoutineDraftTest {
    /** Monday, January 4th. */
    private val today = LocalDate(2027, 1, 4)
    private val daily = quickSchedule(Repeat.Daily, today).copy(time = "09:00")

    private fun details(schedule: RoutineSchedule = daily) = RoutineDetails(
        name = "Triage", prompt = "Look\nat issues", schedule = schedule, provider = "claude", profileId = "work",
        model = "opus", thinking = Thinking("effort", "high"), folder = "worktree", catchUp = false, today = "2027-01-04",
    )

    private fun draft(schedule: RoutineSchedule = daily) = RoutineDraft.of(details(schedule))

    private fun schedule(json: String) = CresoJson.decodeFromString<RoutineSchedule>(json)

    private fun custom(change: CustomSchedule.() -> CustomSchedule) =
        draft().pick(Repeat.Custom).let { it.copy(custom = it.custom.change()) }

    @Test
    fun nothingChangesWithoutAnEdit() {
        val schedules = listOf(Repeat.Daily, Repeat.Weekdays, Repeat.Weekly, Repeat.Monthly)
            .map { quickSchedule(it, today).copy(time = "09:00") } + listOf(
            """{"repeat":"custom","every":3,"unit":"weeks","weekdays":["mon","sun"],"time":"23:59","start":"2026-12-01","ends":{"on":"2027-02-01"}}""",
            """{"repeat":"custom","every":2,"unit":"months","month_day":31,"time":"00:00","start":"2026-12-01","ends":{"after_runs":4}}""",
            """{"repeat":"custom","every":1,"unit":"years","time":"08:00","start":"2026-12-01","ends":"never"}""",
        ).map(::schedule)
        for (schedule in schedules) {
            val fields = draft(schedule).fields()
            assertEquals(schedule, fields.schedule)
            assertEquals("Triage" to "Look\nat issues", fields.name to fields.prompt)
            assertEquals(Triple("work", "opus", Thinking("effort", "high")), Triple(fields.profileId, fields.model, fields.thinking))
            assertEquals("worktree" to false, fields.folder to fields.catchUp)
        }
    }

    @Test
    fun quickChoicesStartToday() {
        assertEquals(listOf("mon"), draft().pick(Repeat.Weekly).fields().schedule.weekdays)
        assertEquals(4, draft().pick(Repeat.Monthly).fields().schedule.monthDay)
        assertEquals(5, draft().pick(Repeat.Weekdays).fields().schedule.weekdays?.size)
        val evening = draft().copy(time = LocalTime(18, 45)).pick(Repeat.Weekly).fields().schedule
        assertEquals("18:45" to "2027-01-04", evening.time to evening.start)
    }

    @Test
    fun theCurrentChoiceKeepsItsDay() {
        val friday = draft(quickSchedule(Repeat.Weekly, LocalDate(2026, 12, 4)))
        assertEquals(friday, friday.pick(Repeat.Weekly))
        assertEquals("Weekly on Friday", friday.label(Repeat.Weekly))
        assertEquals("Monthly on the 4th", friday.label(Repeat.Monthly))
        assertEquals("Weekly on Monday", draft().label(Repeat.Weekly))
        assertEquals(listOf("1st", "2nd", "3rd", "11th", "12th", "13th", "21st", "31st"), listOf(1, 2, 3, 11, 12, 13, 21, 31).map(::ordinal))
    }

    @Test
    fun customStartsFromTheScheduleShownSoFar() {
        val monthly = draft().pick(Repeat.Monthly).pick(Repeat.Custom)
        assertEquals(RepeatUnit.Months to "4", monthly.custom.unit to monthly.custom.monthDay)
        assertEquals("custom", monthly.fields().schedule.repeat)
    }

    @Test
    fun weekdaysOnlyApplyToWeeks() {
        val weeks = custom { copy(unit = RepeatUnit.Weeks).toggle(DayOfWeek.SUNDAY).toggle(DayOfWeek.WEDNESDAY) }
        assertEquals(listOf("mon", "wed", "sun"), weeks.fields().schedule.weekdays)
        assertNull(weeks.copy(custom = weeks.custom.copy(unit = RepeatUnit.Days)).fields().schedule.weekdays)
    }

    @Test
    fun invalidInputIsExplained() {
        val cases = listOf(
            draft().copy(name = " ") to "name",
            draft().copy(prompt = "\n") to "prompt",
            custom { copy(every = "0") } to "1 to 999 days",
            custom { copy(every = "1000") } to "1 to 999",
            custom { copy(every = "2.5") } to "1 to 999",
            custom { copy(unit = RepeatUnit.Months, monthDay = "32") } to "1 to 31",
            custom { copy(ends = EndKind.On, endDate = LocalDate(2027, 1, 3)) } to "before the start",
            custom { copy(ends = EndKind.After, endRuns = "") } to "at least one run",
        )
        for ((draft, text) in cases) {
            val message = assertFailsWith<InvalidRoutine> { draft.fields() }.message.orEmpty()
            assertTrue(text in message, "$text: $message")
        }
    }

    @Test
    fun anotherAgentStartsWithItsOwnDefaults() {
        val other = draft().pickProvider("codex").fields()
        assertEquals(listOf(null, null, null), listOf(other.profileId, other.model, other.thinking))
        assertEquals(draft(), draft().pickProvider("claude"))
    }

    @Test
    fun aScheduleOfANewerComputerIsRefused() {
        assertFailsWith<IllegalArgumentException> { draft(daily.copy(repeat = "hourly")) }
        assertFailsWith<IllegalArgumentException> { draft(daily.copy(unit = "hours")) }
    }
}
