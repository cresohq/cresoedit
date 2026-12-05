// Read-only Creso Pilot overview for one workspace (state, current issue, queue, results,
// manual tests). Data comes from the workspace response and live `pilot_updated` events.

import { renderMarkdown } from "/markdown.js";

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

function section(title) {
  const box = el("section", "git-group pilot-section");
  box.append(el("div", "git-group-title", title));
  return box;
}

/** Renders the Pilot tab. `openChat(chatId)` opens the run's chat in the Companion. */
export function renderPilotTab(container, pilot, openChat) {
  if (!pilot) {
    container.append(
      el("div", "empty-state", "Creso Pilot has not been used in this workspace yet."),
    );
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

  const now = section("Now");
  if (pilot.current) {
    const cur = pilot.current;
    const card = el("div", "chat-card pilot-current");
    const top = el("div", "chat-card-top");
    top.append(el("div", "chat-card-title", `#${cur.number} ${cur.title}`));
    const meta = el("div", "chat-card-meta");
    meta.append(el("span", "chip", cur.phase));
    if (cur.provider) meta.append(el("span", "chip", cur.provider));
    meta.append(el("span", "", formatElapsed(cur.started_at)));
    const actions = el("div", "pilot-actions");
    actions.append(link(cur.url, "Issue on GitHub"));
    if (cur.chat_id) {
      const chatBtn = el("button", "btn btn-secondary btn-sm", "Open chat");
      chatBtn.addEventListener("click", () => openChat(cur.chat_id));
      actions.append(chatBtn);
    }
    card.append(top, meta, actions);
    now.append(card);
  } else {
    now.append(el("div", "chat-card-meta", "No issue in progress."));
  }
  container.append(now);

  const queue = section(`Queue (${pilot.queue.length})`);
  if (pilot.queue.length === 0) {
    queue.append(el("div", "chat-card-meta", "The queue is empty."));
  }
  for (const item of pilot.queue) {
    const row = el("div", "git-file-row");
    const text = el("div", "git-path-wrap");
    text.append(el("span", "git-filename", `#${item.number} ${item.title}`));
    if (item.waiting_on.length > 0) {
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
