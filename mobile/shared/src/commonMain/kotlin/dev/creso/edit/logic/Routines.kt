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

/** What a button of a routine does. */
enum class RoutineAction(val label: String) {
    Run("Run Now"), Stop("Stop"), Pause("Pause"), Resume("Resume"), Edit("Edit"), Delete("Delete")
}

val Routine.isRunning: Boolean get() = lastRun?.result == "running"

/** The buttons of a routine. Without [canStart] (remote approvals are off) only those that end work. */
fun routineActions(routine: Routine, canStart: Boolean): List<RoutineAction> = buildList {
    if (routine.isRunning) add(RoutineAction.Stop) else if (canStart) add(RoutineAction.Run)
    if (!routine.paused) add(RoutineAction.Pause) else if (canStart) add(RoutineAction.Resume)
    if (canStart) add(RoutineAction.Edit)
    add(RoutineAction.Delete)
}
