package dev.creso.edit.logic

import dev.creso.edit.api.BackgroundWakeup
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.RunState

enum class StatusKind { Idle, Working, Connecting, Approval, Background, Error }

data class ChatStatus(val kind: StatusKind, val label: String)

/** Status pill of a chat (`web/background.js`). */
fun chatStatus(summary: ChatSummary, needsApproval: Boolean): ChatStatus = when {
    needsApproval -> ChatStatus(StatusKind.Approval, "Approval")
    summary.usageLimitContinueAtSecs != null -> ChatStatus(StatusKind.Approval, "Waiting")
    summary.runState == RunState.Idle && worksInBackground(summary) ->
        ChatStatus(StatusKind.Background, "Background")
    else -> when (summary.runState) {
        RunState.Working -> ChatStatus(StatusKind.Working, "Working")
        RunState.Connecting -> ChatStatus(StatusKind.Connecting, "Starting")
        RunState.Error -> ChatStatus(StatusKind.Error, "Error")
        RunState.WaitingForApproval -> ChatStatus(StatusKind.Approval, "Approval")
        RunState.Idle -> ChatStatus(StatusKind.Idle, "Idle")
    }
}

private fun worksInBackground(summary: ChatSummary): Boolean =
    summary.backgroundTaskCount > 0 || summary.backgroundWakeup != null

/** Whether archiving would stop something, so the user is asked first (`web/swipe_archive.js`). */
fun archiveNeedsConfirm(chat: ChatSummary): Boolean =
    chat.runState.isBusy || chat.needsApproval || worksInBackground(chat) ||
        chat.usageLimitContinueAtSecs != null

/** Heading of the strip above the message field: `Running in background (2)`. */
fun backgroundHeader(tasks: Int): String =
    if (tasks == 0) "Waiting for wake-up" else "Running in background ($tasks)"

/** `Wakes up at 21:36 · check CI`. */
fun wakeupLabel(wakeup: BackgroundWakeup, times: Times): String {
    val at = "Wakes up at ${times.clock(wakeup.atSecs)}"
    return wakeup.reason.trim().let { if (it.isEmpty()) at else "$at · $it" }
}

/** Author shown above a message: `You`, or the provider that wrote the reply. */
fun messageAuthor(fromUser: Boolean, provider: String?, chatProvider: String): String =
    if (fromUser) "You" else PROVIDER_NAMES[provider] ?: chatProvider.ifEmpty { "Assistant" }

private val PROVIDER_NAMES = mapOf(
    "antigravity" to "Antigravity",
    "codex" to "Codex",
    "cursor" to "Cursor",
    "claude" to "Claude Code",
    "opencode" to "OpenCode",
    "pi" to "Pi",
    "copilot" to "Copilot",
    "qwen" to "Qwen Code",
    "grok" to "Grok",
)

private const val COLLAPSE_LINES = 5
private const val COLLAPSE_CHARS = 360

/** Whether an own message is long enough to start collapsed. */
fun isLongMessage(text: String): Boolean {
    val trimmed = text.trimEnd()
    return trimmed.length > COLLAPSE_CHARS || trimmed.lineSequence().count() > COLLAPSE_LINES
}
