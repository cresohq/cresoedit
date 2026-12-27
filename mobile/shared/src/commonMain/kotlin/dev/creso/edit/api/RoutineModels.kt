package dev.creso.edit.api

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject

/** When a routine runs, as the computer reads and writes it. */
@Serializable
data class RoutineSchedule(
    /** `daily`, `weekdays`, `weekly`, `monthly`, or `custom`. */
    val repeat: String,
    val every: Int = 1,
    /** `days`, `weeks`, `months`, or `years`. */
    val unit: String = "days",
    /** `mon` to `sun`; only for weeks. */
    val weekdays: List<String>? = null,
    /** Only for months. */
    val monthDay: Int? = null,
    /** `08:00` */
    val time: String,
    /** `2027-01-04` */
    val start: String,
    /** `"never"`, `{"on": "2027-06-30"}`, or `{"after_runs": 10}`. */
    val ends: JsonElement = JsonPrimitive("never"),
)

/** What the form of a routine sets. */
@Serializable
data class RoutineFields(
    val name: String,
    val prompt: String,
    val schedule: RoutineSchedule,
    val provider: String,
    val profileId: String? = null,
    val model: String? = null,
    val thinking: Thinking? = null,
    /** `project` or `worktree`. */
    val folder: String,
    val catchUp: Boolean,
)

/** Everything the form shows for one routine, or for a new one (without an ID). */
@Serializable
data class RoutineDetails(
    val id: String? = null,
    /** Identifies what was loaded; an edit sends it back, so it never overwrites a newer change. */
    val version: String? = null,
    val name: String = "",
    val prompt: String = "",
    val schedule: RoutineSchedule,
    val provider: String,
    val profileId: String? = null,
    val model: String? = null,
    val thinking: Thinking? = null,
    val folder: String = "project",
    val catchUp: Boolean = true,
    /** Today on the computer. */
    val today: String,
    val timeZone: String? = null,
    val utcOffsetSecs: Int? = null,
    /** Whether somebody already agreed that agents run without asking in this project. */
    val fullAutoConfirmed: Boolean = false,
)

@Serializable
data class RunRoutineRequest(
    /** Makes a repeat of the same press a no-op on the computer. */
    val requestId: String,
)

/** The fields next to what makes a repeated request harmless. */
internal fun RoutineFields.toCreateRequest(requestId: String, confirmFullAuto: Boolean): JsonObject = with(
    "request_id" to JsonPrimitive(requestId), "confirm_full_auto" to JsonPrimitive(confirmFullAuto),
)

internal fun RoutineFields.toEditRequest(version: String): JsonObject = with("version" to JsonPrimitive(version))

private fun RoutineFields.with(vararg more: Pair<String, JsonElement>): JsonObject =
    JsonObject(CresoJson.encodeToJsonElement(RoutineFields.serializer(), this).jsonObject + more)
