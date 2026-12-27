package dev.creso.edit.logic

import dev.creso.edit.api.RoutineDetails
import dev.creso.edit.api.RoutineFields
import dev.creso.edit.api.RoutineSchedule
import dev.creso.edit.api.Thinking
import kotlinx.datetime.DayOfWeek
import kotlinx.datetime.LocalDate
import kotlinx.datetime.LocalTime
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull

enum class Repeat(val id: String) {
    Daily("daily"), Weekdays("weekdays"), Weekly("weekly"), Monthly("monthly"), Custom("custom")
}

enum class RepeatUnit(val id: String) { Days("days"), Weeks("weeks"), Months("months"), Years("years") }

enum class EndKind { Never, On, After }

/** Input that cannot be saved; the message says what to change. */
class InvalidRoutine(message: String) : Exception(message)

/**
 * What the form of a routine contains (`web/routine_form.js`). The rules are those of the desktop
 * form; the computer checks everything again.
 */
data class RoutineDraft(
    val name: String,
    val prompt: String,
    val repeat: Repeat,
    /** The schedule of a choice other than Custom; Custom starts from it. */
    val quick: RoutineSchedule,
    val time: LocalTime,
    val custom: CustomSchedule,
    val provider: String,
    val profileId: String?,
    val model: String?,
    val thinking: Thinking?,
    val folder: String,
    val catchUp: Boolean,
    /** Today on the computer. */
    val today: LocalDate,
) {
    /** Picks a repeat choice: a quick one starts today, Custom from the schedule shown so far. */
    fun pick(next: Repeat): RoutineDraft = when (next) {
        repeat -> this
        Repeat.Custom -> copy(repeat = next, custom = CustomSchedule.of(quick))
        else -> copy(repeat = next, quick = quickSchedule(next, today))
    }

    /** Weekly and monthly name the day of the current schedule when it is that choice, else today's. */
    fun label(choice: Repeat): String {
        val own = quick.takeIf { it.repeat == choice.id }
        return when (choice) {
            Repeat.Daily -> "Daily"
            Repeat.Weekdays -> "Every weekday"
            Repeat.Weekly -> {
                val day = own?.weekdays?.firstOrNull()?.let(::weekdayOf) ?: today.dayOfWeek
                "Weekly on ${day.name.lowercase().replaceFirstChar(Char::uppercase)}"
            }
            Repeat.Monthly -> "Monthly on the ${ordinal(own?.monthDay ?: today.day)}"
            Repeat.Custom -> "Custom…"
        }
    }

    /** Another agent starts with its own account, model, and thinking level. */
    fun pickProvider(next: String): RoutineDraft =
        if (next == provider) this else copy(provider = next, profileId = null, model = null, thinking = null)

    /** What to send, or [InvalidRoutine]. */
    fun fields(): RoutineFields {
        val name = name.trim().ifEmpty { throw InvalidRoutine("Give the routine a name.") }
        val prompt = prompt.trim().ifEmpty { throw InvalidRoutine("Write the prompt the agent runs.") }
        return RoutineFields(name, prompt, schedule(), provider, profileId, model, thinking, folder, catchUp)
    }

    private fun schedule(): RoutineSchedule =
        if (repeat == Repeat.Custom) custom.schedule(time) else quick.copy(time = time.toString())

    companion object {
        /** @throws IllegalArgumentException for a schedule this app cannot read. */
        fun of(details: RoutineDetails) = RoutineDraft(
            name = details.name,
            prompt = details.prompt,
            repeat = requireNotNull(Repeat.entries.find { it.id == details.schedule.repeat }),
            quick = details.schedule,
            time = LocalTime.parse(details.schedule.time),
            custom = CustomSchedule.of(details.schedule),
            provider = details.provider,
            profileId = details.profileId,
            model = details.model,
            thinking = details.thinking,
            folder = details.folder,
            catchUp = details.catchUp,
            today = LocalDate.parse(details.today),
        )
    }
}

/** The fields under Custom…; numbers stay as typed until they are saved. */
data class CustomSchedule(
    val every: String,
    val unit: RepeatUnit,
    val weekdays: Set<DayOfWeek>,
    val monthDay: String,
    val start: LocalDate,
    val ends: EndKind,
    val endDate: LocalDate,
    val endRuns: String,
) {
    fun toggle(day: DayOfWeek): CustomSchedule = copy(weekdays = if (day in weekdays) weekdays - day else weekdays + day)

    fun schedule(time: LocalTime): RoutineSchedule = RoutineSchedule(
        repeat = Repeat.Custom.id,
        every = every.number(1..MAX_EVERY) ?: throw InvalidRoutine("Repeat every 1 to $MAX_EVERY ${unit.id}."),
        unit = unit.id,
        // Without a weekday, the routine runs on the start date's one, like on the desktop.
        weekdays = weekdays.takeIf { unit == RepeatUnit.Weeks && it.isNotEmpty() }?.sorted()?.map { it.id },
        monthDay = if (unit != RepeatUnit.Months) null
        else monthDay.number(1..31) ?: throw InvalidRoutine("Pick a day of the month from 1 to 31."),
        time = time.toString(),
        start = start.toString(),
        ends = when (ends) {
            EndKind.Never -> JsonPrimitive("never")
            EndKind.On -> {
                if (endDate < start) throw InvalidRoutine("The end date is before the start.")
                JsonObject(mapOf("on" to JsonPrimitive(endDate.toString())))
            }
            EndKind.After -> {
                val runs = endRuns.number(1..Int.MAX_VALUE) ?: throw InvalidRoutine("End after at least one run.")
                JsonObject(mapOf("after_runs" to JsonPrimitive(runs)))
            }
        },
    )

    companion object {
        private const val MAX_EVERY = 999

        fun of(schedule: RoutineSchedule): CustomSchedule {
            val start = LocalDate.parse(schedule.start)
            val ends = schedule.ends as? JsonObject
            val endDate = (ends?.get("on") as? JsonPrimitive)?.contentOrNull?.let(LocalDate::parse)
            val endRuns = (ends?.get("after_runs") as? JsonPrimitive)?.intOrNull
            return CustomSchedule(
                every = schedule.every.toString(),
                unit = requireNotNull(RepeatUnit.entries.find { it.id == schedule.unit }),
                weekdays = schedule.weekdays.orEmpty().mapNotNull(::weekdayOf).toSet().ifEmpty { setOf(start.dayOfWeek) },
                monthDay = (schedule.monthDay ?: start.day).toString(),
                start = start,
                ends = when {
                    endDate != null -> EndKind.On
                    endRuns != null -> EndKind.After
                    else -> EndKind.Never
                },
                endDate = endDate ?: start,
                endRuns = (endRuns ?: 10).toString(),
            )
        }
    }
}

/** The schedule of a repeat choice that starts [today]. The time is filled in when it is saved. */
internal fun quickSchedule(choice: Repeat, today: LocalDate): RoutineSchedule {
    val daily = RoutineSchedule(choice.id, time = "00:00", start = today.toString())
    return when (choice) {
        Repeat.Weekdays -> daily.copy(unit = "weeks", weekdays = DayOfWeek.entries.take(5).map { it.id })
        Repeat.Weekly -> daily.copy(unit = "weeks", weekdays = listOf(today.dayOfWeek.id))
        Repeat.Monthly -> daily.copy(unit = "months", monthDay = today.day)
        Repeat.Daily, Repeat.Custom -> daily
    }
}

/** `mon` to `sun` */
internal val DayOfWeek.id: String get() = name.take(3).lowercase()

internal fun weekdayOf(id: String): DayOfWeek? = DayOfWeek.entries.find { it.id == id }

/** `1st`, `2nd`, `3rd`, `4th`, `11th`, `21st`, … */
internal fun ordinal(day: Int): String = when {
    day % 100 in 11..13 -> "${day}th"
    day % 10 == 1 -> "${day}st"
    day % 10 == 2 -> "${day}nd"
    day % 10 == 3 -> "${day}rd"
    else -> "${day}th"
}

private fun String.number(range: IntRange): Int? = trim().toIntOrNull()?.takeIf { it in range }
