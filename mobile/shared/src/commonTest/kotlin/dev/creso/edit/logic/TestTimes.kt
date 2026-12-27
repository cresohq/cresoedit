package dev.creso.edit.logic

import kotlinx.datetime.LocalDateTime
import kotlinx.datetime.TimeZone
import kotlinx.datetime.TimeZoneContext
import kotlinx.datetime.TransitionHandler
import kotlinx.datetime.toInstant
import kotlin.time.Clock
import kotlin.time.Instant

internal val BERLIN: TimeZone = TimeZoneContext.System.get("Europe/Berlin")

/** A clock the test sets. */
internal class TestClock(var at: Instant) : Clock {
    override fun now(): Instant = at
}

internal fun local(text: String, zone: TimeZone = BERLIN): Instant = LocalDateTime.parse(text).toInstant(zone, TransitionHandler.REJECT_TRANSITIONS)

internal fun secs(text: String): Long = local(text).epochSeconds

/** Times in Berlin at the local time [now]. */
internal fun timesAt(now: String, hour24: Boolean = true): Times = timesAt(local(now), hour24)

internal fun timesAt(now: Instant, hour24: Boolean = true) = Times(TestClock(now), { BERLIN }, { hour24 })
