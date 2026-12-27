// Work the agent keeps running between turns (background commands, monitors, subagents, and a
// scheduled wake-up): the strip above the composer and the badge in the chat list. Same content
// as the desktop strip. Times are absolute, so nothing here needs a timer.

const renderKeys = new WeakMap();
// `${chatId}\n${taskId}` of stop requests sent and not yet answered by the task ending.
const stopping = new Set();
// `wakeupKey(...)` of cancel requests sent and not yet answered by the wake-up going away.
const cancelling = new Set();

/** Pending-request key of a chat's wake-up: a new wake-up gets a new key. */
export function wakeupKey(chatId, wakeup) {
  return `${chatId}\n${wakeup.at_secs}`;
}

/** Drops the keys of `chatId` whose item (task ID, or wake-up key part) is no longer in `live`. */
export function prunePending(keys, chatId, live) {
  for (const key of keys) {
    const [keyChat, keyItem] = key.split("\n");
    if (keyChat === chatId && !live.includes(keyItem)) keys.delete(key);
  }
}

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

function icon(name) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  for (const [key, value] of Object.entries({
    viewBox: "0 0 24 24",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "2",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
    "aria-hidden": "true",
    class: "background-icon",
  })) {
    svg.setAttribute(key, value);
  }
  const add = (tag, attrs) => {
    const node = document.createElementNS(ns, tag);
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
    svg.appendChild(node);
  };
  if (name === "clock") {
    add("circle", { cx: "12", cy: "12", r: "10" });
    add("polyline", { points: "12 6 12 12 16 14" });
  } else {
    add("polyline", { points: "4 17 10 11 4 5" });
    add("line", { x1: "12", y1: "19", x2: "20", y2: "19" });
  }
  return svg;
}

/** `21:36` in the phone's time zone. */
function clockTime(secs) {
  const when = new Date(Number(secs) * 1000);
  if (Number.isNaN(when.getTime())) return null;
  return when.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
}

/** `Wakes up at 21:36 · check CI`, like the desktop. */
export function wakeupLabel(wakeup) {
  const time = clockTime(wakeup.at_secs);
  const when = time ? `at ${time}` : "soon";
  const reason = (wakeup.reason || "").trim();
  return reason ? `Wakes up ${when} · ${reason}` : `Wakes up ${when}`;
}

/** `Running in background (2)`, or `Waiting for wake-up` when only a wake-up is pending. */
export function headerLabel(count) {
  return count === 0 ? "Waiting for wake-up" : `Running in background (${count})`;
}

function row(iconName, label) {
  const line = el("div", "background-row");
  line.append(icon(iconName), el("div", "background-label", label));
  return line;
}

/**
 * Fills the strip above the composer; empty when the agent has no background work.
 * `actions.stop(taskId)` sends the stop request and resolves to whether it went out;
 * `actions.cancelWakeup()` does the same for the pending wake-up;
 * `actions.refresh()` fills the strip again from the chat's current detail.
 */
export function fillBackgroundSlot(container, detail, actions) {
  const chatId = detail.summary?.chat_id || "";
  const tasks = detail.background_tasks || [];
  const wakeup = detail.summary?.background_wakeup || null;
  prunePending(
    stopping,
    chatId,
    tasks.map((task) => task.id),
  );
  prunePending(cancelling, chatId, wakeup ? [String(wakeup.at_secs)] : []);
  const pending = tasks.filter((task) => stopping.has(`${chatId}\n${task.id}`)).map((t) => t.id);
  const wakeupCancelling = wakeup ? cancelling.has(wakeupKey(chatId, wakeup)) : false;
  const renderKey = JSON.stringify([chatId, tasks, wakeup, pending, wakeupCancelling]);
  if (renderKeys.get(container) === renderKey) return;
  renderKeys.set(container, renderKey);

  container.replaceChildren();
  if (tasks.length === 0 && !wakeup) return;

  const strip = el("div", "background-strip");
  strip.setAttribute("role", "status");
  const header = el("div", "background-header");
  header.append(
    icon(tasks.length === 0 ? "clock" : "terminal"),
    el("span", "", headerLabel(tasks.length)),
  );
  strip.append(header);
  if (wakeup) {
    const line = row("clock", wakeupLabel(wakeup));
    const key = wakeupKey(chatId, wakeup);
    const cancel = el(
      "button",
      "btn btn-sm btn-secondary queue-action",
      wakeupCancelling ? "Stopping…" : "Stop",
    );
    cancel.type = "button";
    cancel.disabled = wakeupCancelling;
    cancel.setAttribute("aria-label", "Cancel wake-up");
    cancel.addEventListener("click", async () => {
      cancelling.add(key);
      actions.refresh();
      if (!(await actions.cancelWakeup())) {
        cancelling.delete(key);
        actions.refresh();
      }
    });
    line.append(cancel);
    strip.append(line);
  }

  for (const task of tasks) {
    const line = row("terminal", task.label || task.name || task.description || "Background task");
    if (task.can_stop) {
      const key = `${chatId}\n${task.id}`;
      const busy = stopping.has(key);
      const stop = el("button", "btn btn-sm btn-secondary queue-action", busy ? "Stopping…" : "Stop");
      stop.type = "button";
      stop.disabled = busy;
      stop.setAttribute("aria-label", `Stop background task: ${task.label || task.name}`);
      stop.addEventListener("click", async () => {
        stopping.add(key);
        actions.refresh();
        if (!(await actions.stop(task.id))) {
          stopping.delete(key);
          actions.refresh();
        }
      });
      line.append(stop);
    }
    strip.append(line);
  }
  container.append(strip);
}

/** Chat-list badge (icon and task count), or `null` for a chat without background work. */
export function buildBackgroundBadge(summary) {
  const count = Number(summary.background_task_count) || 0;
  if (count === 0 && !summary.background_wakeup) return null;
  const badge = el("span", "background-badge");
  const label = headerLabel(count);
  badge.title = label;
  badge.setAttribute("aria-label", label);
  badge.append(icon(count === 0 ? "clock" : "terminal"));
  if (count > 0) badge.append(el("span", "", String(count)));
  return badge;
}

/** Whether a chat is between turns while its agent still runs tasks or waits for a wake-up. */
function worksInBackground(summary) {
  return Number(summary.background_task_count) > 0 || Boolean(summary.background_wakeup);
}

/** Status pill of a chat: its style (`kind`) and label. */
export function runStatus(summary, needsApproval) {
  if (needsApproval) return { kind: "waiting_for_approval", label: "Approval" };
  if (summary.usage_limit_continue_at_secs != null) {
    return { kind: "waiting_for_approval", label: "Waiting" };
  }
  const kind = summary.run_state || "idle";
  if (kind === "idle" && worksInBackground(summary)) {
    return { kind: "background", label: "Background" };
  }
  const labels = { working: "Working", connecting: "Starting", error: "Error" };
  return { kind, label: labels[kind] || "Idle" };
}
