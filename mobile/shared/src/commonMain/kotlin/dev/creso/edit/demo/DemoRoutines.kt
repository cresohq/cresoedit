package dev.creso.edit.demo

import dev.creso.edit.api.ApiRequest
import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.api.Routine
import dev.creso.edit.api.RoutineDetails
import dev.creso.edit.api.RoutineFields
import dev.creso.edit.api.RoutineRun
import dev.creso.edit.api.RoutineSchedule
import dev.creso.edit.api.RoutinesResponse
import dev.creso.edit.logic.Repeat
import dev.creso.edit.logic.RepeatUnit
import dev.creso.edit.logic.RoutineDraft
import dev.creso.edit.logic.Times
import dev.creso.edit.logic.id
import dev.creso.edit.logic.quickSchedule
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.datetime.DateTimeUnit
import kotlinx.datetime.LocalDate
import kotlinx.datetime.LocalTime
import kotlinx.datetime.plus
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.put

/** A routine of the demo; [version] grows with every edit. */
internal data class DemoRoutine(
    val id: String,
    val fields: RoutineFields,
    val paused: Boolean = false,
    val lastRun: RoutineRun? = null,
    val version: Int = 1,
)

/** The routines of the demo: they can be changed and run by hand, but never start on their own. */
internal class DemoRoutines(
    private val scope: CoroutineScope,
    private val times: Times,
    start: List<DemoRoutine>,
    private val providers: List<ProviderOption>,
    private val onChange: (workspace: String, List<Routine>) -> Unit,
) {
    private val lists = mutableMapOf(DemoContent.SHOP to start)
    private val runs = mutableMapOf<String, Job>()
    private var confirmed = false
    private var lastId = 0

    /** Answers a request below `…/routines`, or `null` when there is no such routine. */
    fun answer(workspace: String, request: ApiRequest, path: List<String>): JsonElement? {
        val list = lists[workspace].orEmpty()
        val id = path.firstOrNull()
        if (id == null) {
            if (request.method == "GET") return CresoJson.encodeToJsonElement(RoutinesResponse(list.map(::listed)))
            confirmed = true
            lastId += 1
            show(workspace, list + DemoRoutine("new-$lastId", fields(request)))
            return OK
        }
        if (id == "new") return CresoJson.encodeToJsonElement(details(NEW))
        val routine = list.find { it.id == id } ?: return null
        when (path.getOrNull(1)) {
            "run" -> run(workspace, routine)
            "stop" -> stop(workspace, routine)
            "pause" -> change(workspace, id) { it.copy(paused = true) }
            "resume" -> change(workspace, id) { it.copy(paused = false) }
            else -> when (request.method) {
                "GET" -> return CresoJson.encodeToJsonElement(details(routine))
                "PUT" -> change(workspace, id) { it.copy(fields = fields(request), version = it.version + 1) }
                "DELETE" -> {
                    runs.remove(id)?.cancel()
                    show(workspace, list - routine)
                }
            }
        }
        return OK
    }

    private fun fields(request: ApiRequest): RoutineFields =
        CresoJson.decodeFromJsonElement(request.body ?: JsonObject(emptyMap()))

    private fun change(workspace: String, id: String, change: (DemoRoutine) -> DemoRoutine) =
        show(workspace, lists[workspace].orEmpty().map { if (it.id == id) change(it) else it })

    private fun show(workspace: String, list: List<DemoRoutine>) {
        lists[workspace] = list
        onChange(workspace, list.map(::listed))
    }

    private fun run(workspace: String, routine: DemoRoutine) {
        val provider = providers.find { it.provider == routine.fields.provider }?.displayName
        val run = RoutineRun("running", "Running", times.nowSecs(), provider = provider, scheduled = false)
        change(workspace, routine.id) { it.copy(lastRun = run) }
        runs[routine.id] = scope.launch {
            delay(RUN_TIME)
            change(workspace, routine.id) { it.copy(lastRun = run.copy(result = "done", label = "Done")) }
        }
    }

    private fun stop(workspace: String, routine: DemoRoutine) {
        runs.remove(routine.id)?.cancel()
        change(workspace, routine.id) { it.copy(lastRun = it.lastRun?.copy(result = "stopped", label = "Stopped")) }
    }

    // What the app shows

    private fun details(routine: DemoRoutine): RoutineDetails {
        val fields = routine.fields
        val isNew = routine === NEW
        val today = times.today()
        return RoutineDetails(
            id = routine.id.takeIf { !isNew },
            version = routine.version.toString().takeIf { !isNew },
            name = fields.name, prompt = fields.prompt,
            schedule = if (isNew) quickSchedule(Repeat.Daily, today).copy(time = "09:00") else fields.schedule,
            provider = fields.provider, profileId = fields.profileId, model = fields.model, thinking = fields.thinking,
            folder = fields.folder, catchUp = fields.catchUp,
            today = today.toString(), fullAutoConfirmed = confirmed,
        )
    }

    private fun listed(routine: DemoRoutine): Routine {
        val schedule = routine.fields.schedule
        return Routine(
            routine.id, routine.fields.name, describe(details(routine)),
            nextRunAt = nextRun(schedule).takeIf { !routine.paused }, paused = routine.paused, lastRun = routine.lastRun,
        )
    }

    private fun describe(details: RoutineDetails): String {
        val schedule = details.schedule
        val draft = RoutineDraft.of(details)
        val text = when {
            draft.repeat != Repeat.Custom -> draft.label(draft.repeat)
            schedule.every == 1 -> "Every ${schedule.unit.removeSuffix("s")}"
            else -> "Every ${schedule.every} ${schedule.unit}"
        }
        return "$text at ${schedule.time}"
    }

    private fun nextRun(schedule: RoutineSchedule): Long? {
        val start = LocalDate.parse(schedule.start)
        val time = LocalTime.parse(schedule.time)
        val today = times.today()
        return (0..366).asSequence().map { today.plus(it, DateTimeUnit.DAY) }
            .filter { it >= start && matches(schedule, start, it) }
            .firstNotNullOfOrNull { times.futureSecs(it, time) }
    }

    /** Close enough for a demo: only days count how many of them to skip. */
    private fun matches(schedule: RoutineSchedule, start: LocalDate, date: LocalDate): Boolean = when (schedule.unit) {
        RepeatUnit.Weeks.id -> date.dayOfWeek.id in (schedule.weekdays ?: listOf(start.dayOfWeek.id))
        RepeatUnit.Months.id -> date.day == schedule.monthDay
        RepeatUnit.Years.id -> date.day == start.day && date.month == start.month
        else -> (date.toEpochDays() - start.toEpochDays()) % schedule.every == 0L
    }

    private companion object {
        const val RUN_TIME = 6_000L
        val OK: JsonElement = buildJsonObject { put("ok", true) }
        val NEW = DemoRoutine(
            "", RoutineFields("", "", RoutineSchedule("daily", time = "09:00", start = "2026-01-05"), "claude", folder = "project", catchUp = true),
        )
    }
}
