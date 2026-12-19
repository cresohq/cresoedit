# Delegating subtasks to other agents

A chat's agent can hand a focused subtask to another agent the user allowed — another
provider, account profile, or model — and wait for its result. The delegated run shows inline
in the same chat as a subagent block. There is no separate chat or orchestration mode.

## Turning it on

1. **Settings → Agents → Delegation**: turn on **Let chats delegate to other agents** and add
   the allowed agents with **Add agent** (one entry per provider and account profile). For each
   agent you can pick a model (or keep the provider's default) and the role tags `fast` and
   `review`. **Parallel subagents** (default 2, at most 4, across all chats) and **Time limit**
   (default 15 minutes) guard against runaway cost.
2. In a chat, click **Delegation off** in the header to switch it to **Delegation on**. The
   switch is saved with the chat and applies from the next connection: an idle chat reconnects
   with the next message.

Everything is off by default. While delegation is off in Settings or for a chat, nothing is
attached to the chat's agent and no process or timer runs.

## How it works

CresoEdit's built-in MCP server (`cresoedit --mcp`) gets two more tools for chats with
delegation on. The per-session token decides which tools a call may use; the bridge's
`CRESO_MCP_TOOLS` variable only decides what `tools/list` shows.

- `list_delegation_targets` lists the allowed agents with their id, provider, profile, model,
  and roles, plus the parallel and time limits.
- `delegate_task` takes `task` (complete instructions; the subagent does not see the chat),
  an optional `title`, and either a `target` id or a `role`. Without either, the first allowed
  agent runs. It returns JSON with `status` (`completed`, `failed`, `cancelled`, `timed_out`),
  `agent`, `target`, `answer`, `changed_files`, and `error` when it did not complete.

A target whose provider is turned off or whose account profile was removed is never used, and
CresoEdit never falls back to another account. The run starts the target's CLI only when the
call arrives (`crates/creso-ui-agents/src/agent_registry/delegation.rs`) and closes it when the
run ends.

## Rules for subagents

- **Same folder, same rights:** the subagent works in the chat's working directory with the
  chat's approval mode (Ask stays Ask, auto-approve stays auto-approve), never more.
- **Permission prompts** appear in the delegating chat, titled `Subagent <agent>: …`, and the
  answer goes to the subagent.
- **No recursion:** a subagent gets no MCP servers, so it cannot delegate further.
- **Stopping:** the Stop button on the subagent block, stopping the chat's turn, the chat's
  agent exiting or failing, closing the chat, and the time limit all stop the subagent and close
  its process. A run that was going on when CresoEdit quit shows as stopped after a restart.
- **Isolation of output:** the subagent's text never streams into the chat's reply; its tool
  calls show inside the block, and its final answer shows when the block is expanded.

The MCP bridge waits as long as the longest time limit Settings offer, and Codex chats get it
as the MCP server's `tool_timeout_sec`, so a long run is not cut off by Codex's own per-tool
timeout; CresoEdit's own timer ends each run at the limit set when it started.
