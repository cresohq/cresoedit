package dev.creso.edit.logic

import dev.creso.edit.api.ToolCall
import dev.creso.edit.api.ToolStatus

/** A subagent: the call that started it and the calls made inside it. */
data class SubagentBlock(val launch: ToolCall, val children: List<ToolCall>) {
    /** Same rules as `subagent_status` in `creso-agents`. */
    val status: ToolStatus
        get() {
            launch.subagent?.state?.let { return it }
            if (launch.status == ToolStatus.Pending && children.isNotEmpty()) return ToolStatus.Running
            val childRuns = children.any { it.status == ToolStatus.Running || it.status == ToolStatus.Pending }
            return if (launch.status == ToolStatus.Completed && childRuns) ToolStatus.Running else launch.status
        }

    val title: String
        get() = launch.subagent?.label?.trim().orEmpty().let { if (it.isEmpty()) "Subagent" else "Subagent · $it" }

    /** The task and the number of calls the subagent made. */
    val detail: String
        get() {
            val label = launch.subagent?.label?.trim().orEmpty()
            val task = listOf(launch.subagent?.task.orEmpty(), launch.summary)
                .map { it.trim() }
                .firstOrNull { it.isNotEmpty() && !it.equals(label, ignoreCase = true) && it.lowercase() !in GENERIC }
            val count = when (children.size) {
                0 -> null
                1 -> "1 tool call"
                else -> "${children.size} tool calls"
            }
            return listOfNotNull(task, count).joinToString(" · ")
        }

    /** What the subagent did last, empty before its first call. */
    val activity: String
        get() {
            val latest = children.lastOrNull() ?: return ""
            val name = latest.name.trim()
            val summary = latest.summary.substringBefore('\n').trim()
            return when {
                summary.isEmpty() || summary.equals(name, ignoreCase = true) -> name
                name.isEmpty() || summary.startsWith(name) -> summary
                else -> "$name: $summary"
            }
        }

    private companion object {
        /** Tool names that describe no task. */
        val GENERIC = setOf("task", "agent", "subagent", "spawn_subagent", "run invoke_subagent")
    }
}

/** The tool calls of a message as they are shown: plain calls, then subagents (`web/subagents.js`). */
data class GroupedCalls(val calls: List<ToolCall>, val subagents: List<SubagentBlock>) {
    companion object {
        /**
         * Nests calls made inside a subagent under its launch. A call whose launch is not in this
         * message stays a plain call; a launch made inside a subagent belongs to the outer one.
         */
        fun of(toolCalls: List<ToolCall>): GroupedCalls {
            val calls = mutableListOf<ToolCall>()
            val blocks = mutableListOf<Pair<ToolCall, MutableList<ToolCall>>>()
            val byLaunch = mutableMapOf<String, MutableList<ToolCall>>()
            for (call in toolCalls) {
                val parent = call.parentCallId?.takeIf { it != call.callId }?.let { byLaunch[it] }
                if (parent != null) {
                    parent.add(call)
                    if (call.subagent != null) byLaunch[call.callId] = parent
                } else if (call.subagent != null) {
                    val children = mutableListOf<ToolCall>()
                    byLaunch[call.callId] = children
                    blocks.add(call to children)
                } else {
                    calls.add(call)
                }
            }
            return GroupedCalls(calls, blocks.map { (launch, children) -> SubagentBlock(launch, children) })
        }
    }
}
