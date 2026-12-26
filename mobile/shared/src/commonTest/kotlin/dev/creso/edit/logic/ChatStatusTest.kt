package dev.creso.edit.logic

import dev.creso.edit.api.BackgroundWakeup
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.RunState
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class ChatStatusTest {
    private val idle = ChatSummary("c", "w")

    private fun label(summary: ChatSummary, needsApproval: Boolean = false) = chatStatus(summary, needsApproval).label

    @Test
    fun backgroundIsOnlyShownBetweenTurnsWithWorkLeft() {
        val busy = idle.copy(backgroundTaskCount = 1)
        assertEquals("Idle", label(idle))
        assertEquals(ChatStatus(StatusKind.Background, "Background"), chatStatus(busy, needsApproval = false))
        assertEquals("Background", label(idle.copy(backgroundWakeup = BackgroundWakeup(1))))
        assertEquals("Working", label(busy.copy(runState = RunState.Working)))
        assertEquals("Error", label(busy.copy(runState = RunState.Error)))
        assertEquals("Approval", label(busy, needsApproval = true))
        assertEquals("Waiting", label(busy.copy(usageLimitContinueAtSecs = 0)))
    }

    @Test
    fun chatsWithRunningOrWaitingWorkAskBeforeArchiving() {
        assertFalse(archiveNeedsConfirm(idle))
        assertFalse(archiveNeedsConfirm(idle.copy(runState = RunState.Error)))
        assertTrue(archiveNeedsConfirm(idle.copy(runState = RunState.Working)))
        assertTrue(archiveNeedsConfirm(idle.copy(hasPendingPlan = true)))
        assertTrue(archiveNeedsConfirm(idle.copy(backgroundTaskCount = 1)))
        assertTrue(archiveNeedsConfirm(idle.copy(backgroundWakeup = BackgroundWakeup(1))))
        assertTrue(archiveNeedsConfirm(idle.copy(usageLimitContinueAtSecs = 1)))
    }

    @Test
    fun wakeUpsShowTheirTimeAndReason() {
        val times = timesAt("2026-12-08T20:00")
        val at = secs("2026-12-08T21:36")
        assertEquals("Wakes up at 21:36 · check CI", wakeupLabel(BackgroundWakeup(at, " check CI "), times))
        assertEquals("Wakes up at 21:36", wakeupLabel(BackgroundWakeup(at), times))
        assertEquals("Waiting for wake-up", backgroundHeader(0))
        assertEquals("Running in background (2)", backgroundHeader(2))
    }

    @Test
    fun repliesNameTheProviderThatWroteThem() {
        assertEquals("Codex", messageAuthor(false, "codex", "Claude Code"))
        assertEquals("Codex", messageAuthor(false, null, "Codex"))
        assertEquals("Codex", messageAuthor(false, "future", "Codex"))
        assertEquals("Assistant", messageAuthor(false, null, ""))
        assertEquals("You", messageAuthor(true, "codex", "Codex"))
    }

    @Test
    fun longOwnMessagesStartCollapsed() {
        assertFalse(isLongMessage("a\nb\nc\nd\ne\n\n"))
        assertTrue(isLongMessage("a\nb\nc\nd\ne\nf"))
        assertTrue(isLongMessage("a".repeat(361)))
    }
}
