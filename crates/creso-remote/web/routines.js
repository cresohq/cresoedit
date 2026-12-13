// Read-only Routines list for one workspace (name, schedule, next run, paused, last result).
// Data comes from `GET /api/v1/workspaces/{id}/routines` and live `routines_updated` events.
// Routines are created, edited, and run on the desktop only.

const RESULT_CLASSES = {
  running: "badge-working",
  done: "badge-working",
  failed: "badge-error",
  skipped: "badge-approval",
  stopped: "badge-muted",
};

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

function sameDay(a, b) {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

/** "08:00" / "15:05": 24-hour time, like the schedule text the desktop sends. */
function clockTime(date) {
  const pad = (value) => String(value).padStart(2, "0");
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** "Today 08:00", "Tomorrow 08:00", "Yesterday 08:00", or "Mon, Dec 21 08:00". */
export function formatWhen(secs, now = new Date()) {
  const when = new Date(secs * 1000);
  const time = clockTime(when);
  const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  if (sameDay(when, now)) return `Today ${time}`;
  if (sameDay(when, tomorrow)) return `Tomorrow ${time}`;
  if (sameDay(when, yesterday)) return `Yesterday ${time}`;
  const options = { weekday: "short", month: "short", day: "numeric" };
  if (when.getFullYear() !== now.getFullYear()) options.year = "numeric";
  return `${when.toLocaleDateString([], options)} ${time}`;
}

/** The line under a routine's schedule: paused, next run, or no more runs. */
export function nextRunText(routine, now = new Date()) {
  if (routine.paused) return "Paused";
  if (routine.next_run_at == null) return "No more runs";
  return `Next run ${formatWhen(routine.next_run_at, now)}`;
}

/** The newest run in one line ("Done · Claude · Today 08:00"), or `null` before the first run. */
export function lastRunText(run, now = new Date()) {
  if (!run) return null;
  const parts = [run.label, run.provider, formatWhen(run.started_at, now)];
  if (!run.scheduled) parts.push("run by hand");
  if (run.detail) parts.push(run.detail);
  return parts.filter(Boolean).join(" · ");
}

/** Renders the Routines tab. `actions.openChat(chatId)` opens a run's chat. */
export function renderRoutinesTab(container, routines, actions) {
  const header = el("div", "git-header-card");
  const info = el("div");
  info.append(el("div", "git-branch", "Routines"));
  info.append(el("div", "chat-card-meta", "Create and edit routines on the desktop."));
  header.append(info);
  container.append(header);

  if (!routines) {
    container.append(el("div", "empty-state", "Routines are loading for this workspace…"));
    return;
  }
  if (routines.length === 0) {
    container.append(el("div", "empty-state", "No routines in this project yet."));
    return;
  }

  const list = el("section", "git-group pilot-section");
  for (const routine of routines) {
    const card = el("div", `chat-card routine-card${routine.paused ? " is-muted" : ""}`);
    const top = el("div", "chat-card-top");
    top.append(el("div", "chat-card-title", routine.name));
    if (routine.paused) {
      top.append(el("span", "badge badge-muted", "Paused"));
    } else if (routine.last_run) {
      const cls = RESULT_CLASSES[routine.last_run.result] || "badge-muted";
      top.append(el("span", `badge ${cls}`, routine.last_run.label));
    }
    card.append(top);
    card.append(el("div", "chat-card-meta", routine.schedule));
    card.append(el("div", "chat-card-meta", nextRunText(routine)));
    const last = lastRunText(routine.last_run);
    if (last) card.append(el("div", "chat-card-meta", `Last run: ${last}`));
    const chatId = routine.last_run?.chat_id || routine.chat_ids[0];
    if (chatId) {
      const row = el("div", "pilot-actions");
      const open = el("button", "btn btn-secondary btn-sm", "Open last chat");
      open.addEventListener("click", () => actions.openChat(chatId));
      row.append(open);
      card.append(row);
    }
    list.append(card);
  }
  container.append(list);
}
