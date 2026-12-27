// The Routines list of one workspace (name, schedule, next run, paused, last result) and the
// buttons of each routine. Data comes from `GET /api/v1/workspaces/{id}/routines` and live
// `routines_updated` events; the form is in `routine_sheet.js`.

import { otherTimeZone } from "./routine_form.js";
import { APPROVALS_OFF } from "./routine_sheet.js";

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

/** Year, month, day, hour, and minute of `date` in `zone` (`undefined`: the phone's own). */
function dateParts(date, zone) {
  const format = new Intl.DateTimeFormat("en-US", {
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
    timeZone: zone,
  });
  return Object.fromEntries(format.formatToParts(date).map((part) => [part.type, part.value]));
}

/**
 * The computer's clock for `Intl`: its time zone, or UTC and how far to move a date (`shift`)
 * when only the offset is of use. Without either, the phone's own clock.
 */
function clockOf({ timeZone, offsetSecs } = {}) {
  if (timeZone) {
    try {
      new Intl.DateTimeFormat("en-US", { timeZone });
      return { zone: timeZone, shift: 0 };
    } catch {
      // A zone this browser does not know.
    }
  }
  return offsetSecs == null ? { zone: undefined, shift: 0 } : { zone: "UTC", shift: offsetSecs * 1000 };
}

/**
 * "Today 08:00", "Tomorrow 08:00", "Yesterday 08:00", or "Mon, Dec 21 08:00": 24-hour time, like
 * the schedule text the desktop sends. `computer` is its clock (`timeZone`, `offsetSecs`), as in
 * that text.
 */
export function formatWhen(secs, now = new Date(), computer = undefined) {
  const { zone, shift } = clockOf(computer);
  const when = new Date(secs * 1000 + shift);
  const at = dateParts(when, zone);
  const today = dateParts(new Date(now.getTime() + shift), zone);
  const day = (parts) => Date.UTC(Number(parts.year), Number(parts.month) - 1, Number(parts.day));
  const time = `${at.hour}:${at.minute}`;
  const near = { "0": "Today", "1": "Tomorrow", "-1": "Yesterday" }[(day(at) - day(today)) / 86_400_000];
  if (near) return `${near} ${time}`;
  const options = { weekday: "short", month: "short", day: "numeric", timeZone: zone };
  if (at.year !== today.year) options.year = "numeric";
  return `${when.toLocaleDateString([], options)} ${time}`;
}

/** The line under a routine's schedule: paused, next run, or no more runs. */
export function nextRunText(routine, now = new Date(), computer = undefined) {
  if (routine.paused) return "Paused";
  if (routine.next_run_at == null) return "No more runs";
  return `Next run ${formatWhen(routine.next_run_at, now, computer)}`;
}

/** The newest run in one line ("Done · Claude · Today 08:00"), or `null` before the first run. */
export function lastRunText(run, now = new Date(), computer = undefined) {
  if (!run) return null;
  const parts = [run.label, run.provider, formatWhen(run.started_at, now, computer)];
  if (!run.scheduled) parts.push("run by hand");
  if (run.detail) parts.push(run.detail);
  return parts.filter(Boolean).join(" · ");
}

/**
 * The buttons of a routine: `run`, `stop`, `pause`, `resume`, `edit`, `delete`. Without
 * `canStart` (remote approvals are off) only those that end work.
 */
export function routineActions(routine, canStart) {
  const running = routine.last_run?.result === "running";
  const actions = [];
  if (running) actions.push("stop");
  else if (canStart) actions.push("run");
  if (!routine.paused) actions.push("pause");
  else if (canStart) actions.push("resume");
  if (canStart) actions.push("edit");
  actions.push("delete");
  return actions;
}

const ACTION_LABELS = {
  run: "Run now",
  stop: "Stop",
  pause: "Pause",
  resume: "Resume",
  edit: "Edit",
  delete: "Delete",
};

/**
 * Renders the Routines tab. `options.openChat(chatId)` opens a run's chat, `options.create()` the
 * form for a new routine, and `options.act(action, routine)` runs one of {@link routineActions}.
 * `options.canStart` is `false` while remote approvals are off, `options.computer` the computer's
 * clock (`timeZone`, `offsetSecs`).
 */
export function renderRoutinesTab(container, routines, options) {
  const { canStart, computer } = options;
  const header = el("div", "git-header-card");
  const info = el("div");
  info.append(el("div", "git-branch", "Routines"));
  info.append(el("div", "chat-card-meta", "Prompts an agent runs on a schedule, each time in a new chat."));
  const otherZone = otherTimeZone(computer.timeZone, computer.offsetSecs);
  if (otherZone) {
    info.append(el("div", "chat-card-meta", `Times are those of the computer (${otherZone}).`));
  }
  header.append(info);
  if (canStart && routines) {
    const create = el("button", "btn btn-primary btn-sm", "New routine");
    create.addEventListener("click", () => options.create());
    header.append(create);
  }
  container.append(header);
  if (!canStart) container.append(el("div", "routine-note", APPROVALS_OFF));

  if (!routines) {
    container.append(el("div", "empty-state", "Routines are loading for this workspace…"));
    return;
  }
  if (routines.length === 0) {
    const text =
      'No routines yet. A routine runs a prompt again and again at set times, for example "triage new issues" every morning.';
    container.append(el("div", "empty-state", text));
    return;
  }

  const list = el("section", "git-group pilot-section");
  for (const routine of routines) {
    const card = el("div", `chat-card routine-card${routine.paused ? " is-muted" : ""}`);
    const top = el("div", "chat-card-top");
    top.append(el("div", "chat-card-title", routine.name));
    if (routine.paused) top.append(el("span", "badge badge-muted", "Paused"));
    const last = routine.last_run;
    if (last && (!routine.paused || last.result === "running")) {
      top.append(el("span", `badge ${RESULT_CLASSES[last.result] || "badge-muted"}`, last.label));
    }
    card.append(top);
    card.append(el("div", "chat-card-meta", routine.schedule));
    card.append(el("div", "chat-card-meta", nextRunText(routine, new Date(), computer)));
    const lastText = lastRunText(last, new Date(), computer);
    if (lastText) card.append(el("div", "chat-card-meta", `Last run: ${lastText}`));
    const row = el("div", "pilot-actions routine-actions");
    const chatId = last?.chat_id || routine.chat_ids[0];
    if (chatId) row.append(actionButton("Open last chat", () => options.openChat(chatId)));
    for (const action of routineActions(routine, canStart)) {
      row.append(actionButton(ACTION_LABELS[action], () => options.act(action, routine)));
    }
    card.append(row);
    list.append(card);
  }
  container.append(list);
}

function actionButton(label, onClick) {
  const node = el("button", "btn btn-secondary btn-sm", label);
  node.addEventListener("click", onClick);
  return node;
}
