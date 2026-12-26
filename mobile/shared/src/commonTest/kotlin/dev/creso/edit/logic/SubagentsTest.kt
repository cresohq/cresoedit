package dev.creso.edit.logic

import dev.creso.edit.api.Subagent
import dev.creso.edit.api.ToolCall
import dev.creso.edit.api.ToolStatus
import kotlin.test.Test
import kotlin.test.assertEquals

class SubagentsTest {
    private fun call(id: String) = ToolCall(id, "execute", id, status = ToolStatus.Completed)

    private fun launch(id: String, status: ToolStatus, subagent: Subagent = Subagent("Explore")) =
        ToolCall(id, "execute", "Task", status = status, subagent = subagent)

    private fun child(id: String, parent: String, status: ToolStatus = ToolStatus.Completed) =
        ToolCall(id, "execute", id, status = status, parentCallId = parent)

    private fun status(launch: ToolCall, vararg children: ToolCall) = SubagentBlock(launch, children.toList()).status

    @Test
    fun callsMadeInsideASubagentNestUnderItsLaunch() {
        val grouped = GroupedCalls.of(
            listOf(
                call("a"), launch("s1", ToolStatus.Running), child("c1", "s1"),
                call("b"), child("c2", "s1"), child("orphan", "elsewhere"),
            ),
        )
        assertEquals(listOf("a", "b", "orphan"), grouped.calls.map { it.callId })
        val block = grouped.subagents.single()
        assertEquals("s1", block.launch.callId)
        assertEquals(listOf("c1", "c2"), block.children.map { it.callId })
    }

    @Test
    fun aNestedSubagentsCallsStayInTheOuterBlock() {
        val inner = launch("s2", ToolStatus.Running).copy(parentCallId = "s1")
        val grouped = GroupedCalls.of(listOf(launch("s1", ToolStatus.Running), inner, child("c", "s2")))
        assertEquals(listOf("s2", "c"), grouped.subagents.single().children.map { it.callId })
    }

    @Test
    fun theStatusFollowsTheProviderElseRunningChildren() {
        fun state(state: ToolStatus) = Subagent("Explore", state = state)
        assertEquals(ToolStatus.Completed, status(launch("s", ToolStatus.Running, state(ToolStatus.Completed))))
        assertEquals(ToolStatus.Stopped, status(launch("s", ToolStatus.Failed, state(ToolStatus.Stopped))))
        assertEquals(ToolStatus.Skipped, status(launch("s", ToolStatus.Completed, state(ToolStatus.Skipped))))
        val completed = launch("s", ToolStatus.Completed)
        assertEquals(ToolStatus.Running, status(completed, child("c", "s", ToolStatus.Running)))
        assertEquals(ToolStatus.Completed, status(completed, child("c", "s")))
        assertEquals(ToolStatus.Failed, status(launch("s", ToolStatus.Failed)))
        assertEquals(ToolStatus.Running, status(launch("s", ToolStatus.Pending), child("c", "s")))
        assertEquals(ToolStatus.Pending, status(launch("s", ToolStatus.Pending)))
    }

    @Test
    fun theHeadingNamesTheAgentTheTaskAndTheCallCount() {
        val named = SubagentBlock(
            launch("s", ToolStatus.Running, Subagent("Explore", "Find the parser")),
            listOf(child("c", "s")),
        )
        assertEquals("Subagent · Explore", named.title)
        assertEquals("Find the parser · 1 tool call", named.detail)
        val plain = SubagentBlock(launch("s", ToolStatus.Running, Subagent()), emptyList())
        assertEquals("Subagent", plain.title)
        assertEquals("", plain.detail)
        val generic = launch("s", ToolStatus.Running, Subagent(task = "agent")).copy(summary = "Count files")
        assertEquals("Count files", SubagentBlock(generic, emptyList()).detail)
    }

    @Test
    fun theActivityNamesTheLatestCall() {
        fun activity(vararg children: ToolCall) =
            SubagentBlock(launch("s", ToolStatus.Running), children.toList()).activity
        val read = child("c", "s").copy(name = "Read")
        assertEquals("", activity())
        assertEquals("Grep: parser", activity(read, read.copy(name = "Grep", summary = "parser\nmore")))
        assertEquals("Read Cargo.toml", activity(read.copy(summary = "Read Cargo.toml")))
        assertEquals("Read", activity(read.copy(summary = "")))
    }
}
