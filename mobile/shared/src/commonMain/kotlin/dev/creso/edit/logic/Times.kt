package dev.creso.edit.logic

import kotlinx.datetime.DateTimeUnit
import kotlinx.datetime.IllegalTimeZoneException
import kotlinx.datetime.LocalDate
import kotlinx.datetime.LocalDateTime
import kotlinx.datetime.LocalTime
import kotlinx.datetime.TimeZone
import kotlinx.datetime.TimeZoneContext
import kotlinx.datetime.UtcOffset
import kotlinx.datetime.asTimeZone
import kotlinx.datetime.offsetIn
import kotlinx.datetime.plus
import kotlinx.datetime.toInstant
import kotlinx.datetime.toLocalDateTime
import kotlin.time.Clock
import kotlin.time.Duration.Companion.days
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

    fun today(): LocalDate = now().toLocalDateTime(zone()).date

    /** The same in the time zone [name], or [offsetSecs] ahead of UTC when it is not known here. */
    fun inZone(name: String?, offsetSecs: Int? = null): Times {
        val other = zoneOf(name) ?: offsetSecs?.let { UtcOffset(seconds = it).asTimeZone() } ?: return this
        return Times(clock, { other }, hour24)
    }

    /**
     * Name of the computer's time zone when its clock shows another time than the phone's, now or
     * in another season, else `null`. [offsetSecs] is compared when [name] is not known.
     */
    fun otherZone(name: String?, offsetSecs: Int? = null): String? {
        val here = zone()
        val there = zoneOf(name)
        if (there == null) {
            if (name != null) return name
            if (offsetSecs == null || offsetSecs == now().offsetIn(here).totalSeconds) return null
            return "UTC${UtcOffset(seconds = offsetSecs).toString().removeSuffix("Z")}"
        }
        val differs = (0..3).map { now() + (it * 91).days }.any { it.offsetIn(there) != it.offsetIn(here) }
        return name.takeIf { differs }
    }

    private fun zoneOf(name: String?): TimeZone? = try {
        name?.let(TimeZoneContext.System::get)
    } catch (_: IllegalTimeZoneException) {
        null
    }

    /** `21:36`, or `9:36 PM`. */
    fun clock(secs: Long): String = clock(local(secs).time)

    fun clock(time: LocalTime): String {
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

    /** `Mon, Dec 21`, with the year when it is not this one. */
    fun date(date: LocalDate): String = "${weekday(date)}, ${monthDay(date)}"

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
        val today = today()
        return (0..7).firstNotNullOfOrNull { futureSecs(today.plus(it, DateTimeUnit.DAY), time) }
    }

    /** Unix seconds of this date and time when it exists and is still ahead. */
    internal fun futureSecs(date: LocalDate, time: LocalTime): Long? {
        val now = now()
        return instantsOf(LocalDateTime(date, time)).firstOrNull { it > now }?.epochSeconds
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
        (date.toEpochDays() - today().toEpochDays()).toInt()

    private fun monthDay(date: LocalDate): String {
        val month = MONTHS[date.month.ordinal]
        val year = if (date.year == today().year) "" else ", ${date.year}"
        return "$month ${date.day}$year"
    }

    private fun weekday(date: LocalDate): String = WEEKDAYS[date.dayOfWeek.ordinal]

    private companion object {
        val MONTHS =
            listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
        val WEEKDAYS = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
    }
}
