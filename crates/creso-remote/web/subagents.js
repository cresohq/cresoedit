// Subagent blocks in the chat: a tool call that started a subagent (`subagent` set) with the
// calls made inside it (`parent_call_id`). Mirrors `group_tool_calls` and `subagent_status` in
// `creso-agents` and the desktop's subagent heading.

/**
 * Nests the calls made inside a subagent under their launch (`subagent` set), as the desktop
 * does. A call whose launch is not in this message stays top-level.
 */
export function groupToolCalls(toolCalls) {
  const entries = [];
  // Launch call ID → its block. A launch made inside a subagent belongs to the outer block, so
  // its own calls land there too.
  const launches = new Map();
  for (const tc of toolCalls) {
    const parent = tc.parent_call_id && tc.parent_call_id !== tc.call_id
      ? launches.get(tc.parent_call_id)
      : undefined;
    if (parent) {
      parent.children.push(tc);
      if (tc.subagent) launches.set(tc.call_id, parent);
    } else if (tc.subagent) {
      const entry = { launch: tc, children: [] };
      launches.set(tc.call_id, entry);
      entries.push(entry);
    } else {
      entries.push({ call: tc });
    }
  }
  return entries;
}

/** Mirrors `subagent_status` in `creso-agents`. */
export function subagentStatus(launch, children) {
  switch (launch.subagent?.state) {
    case "Running":
      return "Running";
    case "Completed":
      return "Completed";
    case "Failed":
      return "Failed";
    case "Stopped":
      return "Stopped";
    case "Skipped":
      return "Skipped";
    default:
      break;
  }
  if (launch.status === "Pending" && children.length > 0) return "Running";
  const childRuns = children.some((c) => c.status === "Running" || c.status === "Pending");
  return launch.status === "Completed" && childRuns ? "Running" : launch.status;
}

/** Tool names that are no task description of their own. */
const GENERIC_LAUNCH_TITLES = new Set(["task", "agent", "subagent", "spawn_subagent", "run invoke_subagent"]);

/** `Subagent · Explore`, and the task with the number of calls the subagent made. */
export function subagentHeading(launch, children) {
  const info = launch.subagent || {};
  const label = (info.label || "").trim();
  const title = label ? `Subagent · ${label}` : "Subagent";
  const task =
    [info.task, launch.summary]
      .map((t) => (t || "").trim())
      .find((t) => t && t.toLowerCase() !== label.toLowerCase() && !GENERIC_LAUNCH_TITLES.has(t.toLowerCase())) || "";
  const count = children.length === 1 ? "1 tool call" : `${children.length} tool calls`;
  const detail = children.length > 0 ? [task, count].filter(Boolean).join(" · ") : task;
  return { title, detail };
}

/**
 * Splits grouped entries into plain calls and subagent blocks, like `split_tool_calls` in
 * `creso-agents`: subagents render as their own cards, never inside the "N tool calls" group.
 */
export function splitToolCalls(entries) {
  const calls = [];
  const subagents = [];
  for (const entry of entries) {
    if (entry.launch) subagents.push(entry);
    else calls.push(entry.call);
  }
  return { calls, subagents };
}

/** What a subagent did last: its latest call's name and summary, or "" before its first call. */
export function subagentActivity(children) {
  const latest = children[children.length - 1];
  if (!latest) return "";
  const name = (latest.name || "").trim();
  const summary = (latest.summary || "").split("\n")[0].trim();
  if (!summary || summary.toLowerCase() === name.toLowerCase()) return name;
  return !name || summary.startsWith(name) ? summary : `${name}: ${summary}`;
}
