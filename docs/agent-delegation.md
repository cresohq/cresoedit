# Delegating subtasks to other agents

A chat's agent can hand a focused subtask to another agent the user allowed — another
provider, account profile, or model — and wait for its result or keep working. The delegated run shows inline
in the same chat as a subagent block. There is no separate chat or orchestration mode.

## Turning it on

1. In **Settings → AI → Delegation**, turn on **Let chats delegate to other agents** and add
   the allowed agents with **Add agent** (one entry per provider and account profile). For each
   agent you can pick a model, an effort, and built-in or custom roles, or temporarily disable the agent.
   **Parallel subagents** (default 2, at most 4, across all chats) and **Time limit**
   (default 15 minutes) guard against runaway cost.
2. In a chat, click the delegation icon in the header. It is filled while delegation is on, and
   its tooltip names the state (**Delegation off**, **Delegation on**). The switch is saved with
   the chat and applies from the next connection: an idle chat reconnects with the next message.

Everything is off by default. While delegation is off in Settings or for a chat, nothing is
attached to the chat's agent and no process or timer runs.

## How it works

CresoEdit's built-in MCP server (`cresoedit --mcp`) gets six more tools for chats with
delegation on. The per-session token decides which tools a call may use; the bridge's
`CRESO_MCP_TOOLS` variable only decides what `tools/list` shows.

- `list_delegation_targets` lists the allowed agents with their id, provider, profile, model, effort (when one is set),
  role definitions, read-only support, readiness and any suggested fix, plus the parallel and time limits.
- `delegate_task` takes `task` (complete instructions; the subagent does not see the chat),
  an optional `title`, and either a `target` id or a `role`. Without either, the first allowed
  agent runs. It returns JSON with `status` (`completed`, `failed`, `cancelled`, `timed_out`),
  `run_id`, `agent`, `target`, `answer`, `changed_files`, duration, tool titles, overlap warnings,
  reported usage and any error. Optional `files` adds paths to the prompt. With `background: true`
  the call returns a run id immediately.
- `get_task_status(run_id)` checks progress and `cancel_task(run_id)` stops a run.
- `wait_for_tasks(run_ids, mode, timeout_seconds)` waits for `any` or `all` and includes unfinished
  runs on timeout. By default, unwatched background completions wake the chat in one turn
  when the last finishes. Failures wake it early.
- `continue_task(run_id, message)` reuses a successful session for up to ten minutes or until
  the chat closes. Each follow-up has a fresh run id and supports `background`.

A target whose provider is turned off or whose account profile was removed is never used, and
CresoEdit never falls back to another account. The run starts the target's CLI only when the
call arrives. Listing agents also probes CLI readiness on demand.

What happens in a run is decided in `crates/creso-agents/src/delegation.rs`, without any user
interface: starting, time limits, retries, follow-ups, waits, permission prompts, and results. The
app implements its `DelegationHost` trait in
`crates/creso-ui-agents/src/agent_registry/delegation/host.rs`, which gives it the open sessions,
settings, and timers.

## Rules for subagents

- All subagents work in the chat's folder. Keep concurrent edits in separate files.
  Writable runs inherit the chat's approval mode. With `read_only: true` or a read-only
  role such as `review` or `explore`, Codex uses a read-only sandbox and Claude uses plan mode.
  CresoEdit denies permission requests and flags reported changes.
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
