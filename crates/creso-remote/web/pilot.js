// Creso Pilot overview for one workspace (state, running issues, queue, results, manual
// tests). Data comes from the workspace response and live `pilot_updated` events.

import { renderMarkdown } from "/markdown.js";
import { pilotRuns, runChips, stopIssueAction } from "/pilot_runs.js";

const STATE_LABELS = {
  idle: "Idle",
  running: "Running",
  paused: "Paused",
  waiting: "Waiting for a provider",
};

const RESULT_CLASSES = {
  merged: "badge-working",
  pr_open: "badge-working",
  blocked: "badge-approval",
  failed: "badge-error",
};

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

function link(url, text) {
  const a = el("a", "pilot-link", text);
  a.href = url;
  a.target = "_blank";
  a.rel = "noopener noreferrer";
  return a;
}

export function formatElapsed(startedAtSecs, nowMs = Date.now()) {
  const secs = Math.max(0, Math.floor(nowMs / 1000) - startedAtSecs);
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m`;
  return `${Math.floor(mins / 60)}h ${mins % 60}m`;
}

function formatClock(secs) {
  return new Date(secs * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function button(label, className, onClick) {
  const btn = el("button", `btn ${className} btn-sm`, label);
  btn.addEventListener("click", onClick);
  return btn;
}

/** Start, Pause, and Stop in one row; buttons that do not apply are disabled. */
function renderControls(pilot, control) {
  const wrap = el("div");
  const row = el("div", "pilot-controls");
  const running = pilot.state === "running" || pilot.state === "waiting";
  const startLabel =
    pilot.state === "waiting" ? "Retry now" : pilot.state === "paused" ? "Resume" : "Start";
  const start = button(startLabel, "btn-primary", () => control("play"));
  start.disabled = !(pilot.can_start || pilot.state === "waiting");
  const pause = button("Pause", "btn-secondary", () => control("pause"));
  pause.disabled = !running;
  const stop = button("Stop", "btn-secondary", () => {
    if (confirm("Stop Creso Pilot? Every running issue goes back to the queue.")) {
      control("stop");
    }
  });
  stop.disabled = pilot.state === "idle";
  row.append(start, pause, stop);
  wrap.append(row);
  if (!pilot.can_start && pilot.start_blocker) {
    wrap.append(el("div", "pilot-blocker", pilot.start_blocker));
  }
  return wrap;
}

/**
 * Refresh button and when the desktop last loaded the queue. Refresh works while the Pilot is
 * idle or paused; while it runs, it loads the queue itself.
 */
function renderQueueTools(pilot, control) {
  const row = el("div", "pilot-queue-tools");
  const loading = Boolean(pilot.queue_loading);
  const label = loading ? "Refreshing…" : "Refresh";
  const refresh = button(label, "btn-secondary", () => control("refresh"));
  refresh.disabled = loading || !(pilot.state === "idle" || pilot.state === "paused");
  row.append(refresh);
  if (pilot.queue_loaded_at) {
    row.append(el("span", "chat-card-meta", `Updated ${formatClock(pilot.queue_loaded_at)}`));
  }
  return row;
}

function section(title) {
  const box = el("section", "git-group pilot-section");
  box.append(el("div", "git-group-title", title));
  return box;
}

/** One running issue: step, slot, provider, elapsed time, and its own Stop button. */
function renderRun(cur, runCount, { openChat, control }) {
  const card = el("div", "chat-card pilot-current");
  const top = el("div", "chat-card-top");
  top.append(el("div", "chat-card-title", `#${cur.number} ${cur.title}`));
  const meta = el("div", "chat-card-meta");
  for (const chip of runChips(cur, runCount)) meta.append(el("span", "chip", chip));
  if (cur.retry_at) meta.append(el("span", "", `retry at ${formatClock(cur.retry_at)}`));
  meta.append(el("span", "", formatElapsed(cur.started_at)));
  const actions = el("div", "pilot-actions");
  actions.append(link(cur.url, "Issue on GitHub"));
  if (cur.chat_id) {
    const chatBtn = el("button", "btn btn-secondary btn-sm", "Open chat");
    chatBtn.addEventListener("click", () => openChat(cur.chat_id));
    actions.append(chatBtn);
  }
  if (cur.step !== "stopping") {
    actions.append(
      button("Stop", "btn-secondary", () => {
        if (confirm(`Stop #${cur.number}? It goes back to the queue; other issues keep running.`)) {
          control(stopIssueAction(cur.number));
        }
      }),
    );
  }
  card.append(top, meta, actions);
  return card;
}

/**
 * Renders the Pilot tab. `actions.openChat(chatId)` opens the run's chat;
 * `actions.control("play" | "pause" | "stop" | "refresh" | { stop_issue: { issue } })` sends a
 * Pilot button press. `loaded` says that a missing `pilot` is known to be missing: no CresoEdit has
 * the project open that could run it.
 */
export function renderPilotTab(container, pilot, loaded, actions) {
  const { openChat, control } = actions;
  if (!pilot) {
    const text = loaded
      ? "Creso Pilot needs this project to be open in CresoEdit on your computer."
      : "Creso Pilot is loading for this workspace…";
    container.append(el("div", "empty-state", text));
    return;
  }

  const header = el("div", "git-header-card");
  const info = el("div");
  info.append(el("div", "git-branch", "Creso Pilot"));
  let sub = pilot.state_label || STATE_LABELS[pilot.state] || pilot.state;
  if (pilot.state === "waiting" && pilot.retry_at) {
    sub += ` · retry at ${formatClock(pilot.retry_at)}`;
  }
  info.append(el("div", "chat-card-meta", sub));
  header.append(info, el("span", `badge pilot-state-${pilot.state}`, STATE_LABELS[pilot.state] || pilot.state));
  container.append(header);
  container.append(renderControls(pilot, control));
  if (pilot.error) {
    container.append(el("div", "pilot-error", pilot.error));
  }

  const runs = pilotRuns(pilot);
  const now = section(runs.length > 1 ? `Now (${runs.length})` : "Now");
  for (const cur of runs) {
    now.append(renderRun(cur, runs.length, { openChat, control }));
  }
  if (runs.length === 0) {
    now.append(el("div", "chat-card-meta", "No issue in progress."));
  }
  container.append(now);

  const queue = section(`Queue (${pilot.queue.length})`);
  queue.append(renderQueueTools(pilot, control));
  if (pilot.queue.length === 0) {
    const loaded = pilot.queue_loaded_at || pilot.queue_loading;
    const empty = loaded ? "The queue is empty." : "The queue has not been loaded yet.";
    queue.append(el("div", "chat-card-meta", empty));
  }
  for (const item of pilot.queue) {
    const row = el("div", "git-file-row");
    const text = el("div", "git-path-wrap");
    text.append(el("span", "git-filename", `#${item.number} ${item.title}`));
    if (item.needs) {
      row.classList.add("is-muted");
      text.append(el("span", "git-dir", item.needs));
    } else if (item.waiting_on.length > 0) {
      text.append(el("span", "git-dir", `waits for ${item.waiting_on.map((n) => `#${n}`).join(", ")}`));
    }
    row.append(text);
    queue.append(row);
  }
  container.append(queue);

  const results = section("Results");
  if (pilot.results.length === 0) {
    results.append(el("div", "chat-card-meta", "No issues finished yet."));
  }
  for (const result of pilot.results) {
    const row = el("div", "git-file-row");
    row.append(el("span", `badge ${RESULT_CLASSES[result.kind] || "badge-muted"}`, result.label));
    const text = el("div", "git-path-wrap");
    text.append(el("span", "git-filename", `#${result.number} ${result.title}`));
    const details = [result.provider, result.detail].filter(Boolean).join(" · ");
    if (details) text.append(el("span", "git-dir", details));
    row.append(text);
    if (result.url) row.append(link(result.url, "Open"));
    results.append(row);
  }
  container.append(results);

  const open = pilot.manual_tests.filter((t) => !t.tested).length;
  const tests = section(`Manual tests (${open} open)`);
  if (pilot.manual_tests.length === 0) {
    tests.append(el("div", "chat-card-meta", "Nothing to test yet."));
  }
  for (const test of pilot.manual_tests) {
    const box = el("details", `pilot-test${test.tested ? " tested" : ""}`);
    const summary = el("summary", "", `${test.tested ? "✓ " : ""}${test.heading}`);
    box.append(summary);
    if (test.body) {
      const body = el("div", "pilot-test-body markdown");
      body.append(renderMarkdown(test.body));
      box.append(body);
    }
    tests.append(box);
  }
  container.append(tests);
}
