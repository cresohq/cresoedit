package dev.creso.edit.logic

import dev.creso.edit.api.AccountUsage
import dev.creso.edit.api.UsageLimit
import kotlin.math.roundToInt

enum class UsageLevel { Ok, Warn, Danger }

/** Usage limits of the agent accounts (`web/usage.js`). */
object Usage {
    /** [limit] as of [now]: empty again once its reset time has passed. */
    fun current(limit: UsageLimit, now: Long): UsageLimit =
        if (limit.resetsAt == null || limit.resetsAt > now) limit else limit.copy(usedPercent = 0.0, resetsAt = null)

    fun level(percent: Double): UsageLevel = when {
        percent >= 90 -> UsageLevel.Danger
        percent >= 70 -> UsageLevel.Warn
        else -> UsageLevel.Ok
    }

    /** `now`, `45m`, `2h 14m`, `3d 6h`: time until [at]. */
    fun countdown(at: Long, now: Long): String {
        val minutes = (at - now).coerceAtLeast(0) / 60
        val hours = minutes / 60
        val days = hours / 24
        return when {
            minutes < 1 -> "now"
            minutes < 60 -> "${minutes}m"
            hours < 24 -> if (minutes % 60 > 0) "${hours}h ${minutes % 60}m" else "${hours}h"
            else -> if (hours % 24 > 0) "${days}d ${hours % 24}h" else "${days}d"
        }
    }

    /** `Resets in 2h 14m · 15:05`, or `null` when the reset time is not known. */
    fun resetText(limit: UsageLimit, times: Times): String? {
        val at = limit.resetsAt ?: return null
        val left = countdown(at, times.nowSecs())
        return "Resets ${if (left == "now") left else "in $left"} · ${times.reset(at)}"
    }

    /**
     * The limit shown above a chat: always the 5-hour one when the account has it. Otherwise the
     * first, unless another one is fuller and at least 70% used.
     */
    fun headline(limits: List<UsageLimit>): UsageLimit? {
        limits.find { it.shortLabel == "5h" }?.let { return it }
        val fullest = limits.maxByOrNull { it.usedPercent } ?: return null
        return if (level(fullest.usedPercent) == UsageLevel.Ok) limits.first() else fullest
    }

    fun percent(limit: UsageLimit): Int = limit.usedPercent.roundToInt()

    fun ageText(ageSecs: Long?): String? = when {
        ageSecs == null -> null
        ageSecs < 60 -> "Updated just now"
        ageSecs < 3600 -> "Updated ${ageSecs / 60} min ago"
        else -> "Updated ${ageSecs / 3600} h ago"
    }

    /** What an account shows instead of bars, or `null` when it has limits. */
    fun note(account: AccountUsage): String? = when {
        account.limits.isNotEmpty() -> null
        account.refreshing -> "Reading…"
        account.problem == "not_signed_in" -> "Not signed in"
        else -> "No usage data"
    }
}
