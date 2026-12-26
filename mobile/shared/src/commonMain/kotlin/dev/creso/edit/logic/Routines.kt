package dev.creso.edit.logic

import dev.creso.edit.api.Routine
import dev.creso.edit.api.RoutineRun

/** The line under a routine's schedule: paused, next run, or no more runs. */
fun nextRunText(routine: Routine, times: Times): String = when {
    routine.paused -> "Paused"
    routine.nextRunAt == null -> "No more runs"
    else -> "Next run ${times.day(routine.nextRunAt)}"
}

/** The newest run in one line: `Done · Claude · Today 08:00`. */
fun lastRunText(run: RoutineRun, times: Times): String = listOf(
    run.label,
    run.provider.orEmpty(),
    times.day(run.startedAt),
    if (run.scheduled) "" else "run by hand",
    run.detail,
).filter { it.isNotEmpty() }.joinToString(" · ")
