package dev.creso.edit.logic

import dev.creso.edit.api.Routine
import dev.creso.edit.api.RoutineRun
import kotlin.test.Test
import kotlin.test.assertEquals

class RoutinesTest {
    private val times = timesAt("2026-12-14T10:00")

    @Test
    fun theNextRunCoversPausedAndFinishedRoutines() {
        val routine = Routine("r", nextRunAt = secs("2026-12-15T08:00"))
        assertEquals("Next run Tomorrow 08:00", nextRunText(routine, times))
        assertEquals("Paused", nextRunText(routine.copy(paused = true), times))
        assertEquals("No more runs", nextRunText(routine.copy(nextRunAt = null), times))
    }

    @Test
    fun theLastRunJoinsTheKnownParts() {
        val run = RoutineRun(
            label = "Skipped",
            startedAt = secs("2026-12-14T08:00"),
            detail = "Every provider hit its usage limit",
        )
        assertEquals("Skipped · Today 08:00 · Every provider hit its usage limit", lastRunText(run, times))
        val manual = run.copy(label = "Done", provider = "Claude", detail = "", scheduled = false)
        assertEquals("Done · Claude · Today 08:00 · run by hand", lastRunText(manual, times))
    }
}
