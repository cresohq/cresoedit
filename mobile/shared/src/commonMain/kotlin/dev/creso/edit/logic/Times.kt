package dev.creso.edit.logic

import kotlinx.datetime.DateTimeUnit
import kotlinx.datetime.LocalDate
import kotlinx.datetime.LocalDateTime
import kotlinx.datetime.LocalTime
import kotlinx.datetime.TimeZone
import kotlinx.datetime.TimeZoneContext
import kotlinx.datetime.UtcOffset
import kotlinx.datetime.offsetIn
import kotlinx.datetime.plus
import kotlinx.datetime.toInstant
import kotlinx.datetime.toLocalDateTime
import kotlin.time.Clock
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Instant

/** Dates and times as the app shows them. [hour24] follows the phone's setting. */
class Times(
    private val clock: Clock = Clock.System,
    private val zone: () -> TimeZone = { TimeZoneContext.System.currentTimeZone() },
    private val hour24: () -> Boolean = { true },
) {
    fun now(): Instant = clock.now()

    fun nowSecs(): Long = now().epochSeconds

    /** `21:36`, or `9:36 PM`. */
    fun clock(secs: Long): String = clock(local(secs).time)

    private fun clock(time: LocalTime): String {
        val minute = time.minute.toString().padStart(2, '0')
        if (hour24()) return "${time.hour.toString().padStart(2, '0')}:$minute"
        val hour = (time.hour + 11) % 12 + 1
        return "$hour:$minute ${if (time.hour < 12) "AM" else "PM"}"
    }

    /** Time next to a message: only the time today, `Yesterday 14:32`, else with the date. */
    fun message(secs: Long?): String {
        if (secs == null || secs <= 0) return ""
        val at = local(secs)
        return when (daysFromToday(at.date)) {
            0 -> clock(at.time)
            -1 -> "Yesterday ${clock(at.time)}"
            else -> "${monthDay(at.date)} ${clock(at.time)}"
        }
    }

    /** `Today 08:00`, `Tomorrow 08:00`, `Yesterday 08:00`, or `Mon, Dec 21 08:00`. */
    fun day(secs: Long): String {
        val at = local(secs)
        val day = when (daysFromToday(at.date)) {
            0 -> "Today"
            1 -> "Tomorrow"
            -1 -> "Yesterday"
            else -> "${weekday(at.date)}, ${monthDay(at.date)}"
        }
        return "$day ${clock(at.time)}"
    }

    /** `15:05` today, else `Mon, Dec 21 15:05`. */
    fun reset(secs: Long): String {
        val at = local(secs)
        if (daysFromToday(at.date) == 0) return clock(at.time)
        return "${weekday(at.date)}, ${monthDay(at.date)} ${clock(at.time)}"
    }

    /** `12m`, `2h 5m`: how long something runs. */
    fun elapsed(sinceSecs: Long): String {
        val minutes = (nowSecs() - sinceSecs).coerceAtLeast(0) / 60
        return if (minutes < 60) "${minutes}m" else "${minutes / 60}h ${minutes % 60}m"
    }

    /** Default time to plan a message for: one minute from now. */
    fun defaultPlanTime(): LocalTime {
        val next = (now() + 1.minutes).toLocalDateTime(zone())
        return LocalTime(next.hour, next.minute)
    }

    /**
     * Unix seconds of the next [time] after now: today if it is still ahead, otherwise tomorrow.
     * A time skipped by the change to summer time comes on the next day; one that happens twice
     * is the next of the two.
     */
    fun nextOccurrence(time: LocalTime): Long? {
        val now = now()
        val today = now.toLocalDateTime(zone()).date
        for (offset in 0..7) {
            val date = today.plus(offset, DateTimeUnit.DAY)
            instantsOf(LocalDateTime(date, time)).firstOrNull { it > now }?.let {
                return it.epochSeconds
            }
        }
        return null
    }

    /** Every instant with this local time: none in a gap, two when the hour repeats. */
    private fun instantsOf(local: LocalDateTime): List<Instant> {
        val zone = zone()
        val near = local.toInstant(UtcOffset.ZERO)
        val offsets = listOf(-26, -12, 0, 12, 26).map { (near + it.hours).offsetIn(zone) }.toSet()
        return offsets.map { local.toInstant(it) }
            .filter { it.toLocalDateTime(zone) == local }
            .sorted()
    }

    private fun local(secs: Long): LocalDateTime =
        Instant.fromEpochSeconds(secs).toLocalDateTime(zone())

    private fun daysFromToday(date: LocalDate): Int =
        (date.toEpochDays() - now().toLocalDateTime(zone()).date.toEpochDays()).toInt()

    private fun monthDay(date: LocalDate): String {
        val month = MONTHS[date.month.ordinal]
        val year = if (date.year == now().toLocalDateTime(zone()).year) "" else ", ${date.year}"
        return "$month ${date.day}$year"
    }

    private fun weekday(date: LocalDate): String = WEEKDAYS[date.dayOfWeek.ordinal]

    private companion object {
        val MONTHS =
            listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
        val WEEKDAYS = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
    }
}
