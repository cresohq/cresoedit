// "Plan for later" in the chat composer, like the clock in the desktop composer: a compact
// toolbar above the text field while it is focused. Picking a time makes Send plan the draft on
// the host instead of sending it now. Nothing here runs while the composer is not in use.

/** `HH:MM` of the given hour and minute. */
function hhmm(hours, minutes) {
  return `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}`;
}

/** Default picker value: one minute after `now`, like the desktop picker. */
export function defaultPlanTime(now = new Date()) {
  const next = new Date(now.getTime() + 60 * 1000);
  return hhmm(next.getHours(), next.getMinutes());
}

/**
 * All instants on the local calendar date `(year, month, day)` whose local wall-clock time is
 * `hours:minutes:00`, sorted ascending. Returns 0 instants for a spring-forward gap and 2 for a
 * fall-back repeated hour.
 */
function localTimeInstantsOnDate(year, month, day, hours, minutes, extraOffset) {
  const offsets = new Set([
    extraOffset,
    new Date(year, month, day - 1, 12, 0, 0, 0).getTimezoneOffset(),
    new Date(year, month, day, 0, 0, 0, 0).getTimezoneOffset(),
    new Date(year, month, day, 6, 0, 0, 0).getTimezoneOffset(),
    new Date(year, month, day, 12, 0, 0, 0).getTimezoneOffset(),
    new Date(year, month, day, 18, 0, 0, 0).getTimezoneOffset(),
    new Date(year, month, day + 1, 0, 0, 0, 0).getTimezoneOffset(),
    new Date(year, month, day + 1, 12, 0, 0, 0).getTimezoneOffset(),
  ]);
  const baseUtc = Date.UTC(year, month, day, hours, minutes, 0, 0);
  const matches = [];
  for (const offsetMins of offsets) {
    const ms = baseUtc + offsetMins * 60 * 1000;
    const candidate = new Date(ms);
    if (
      candidate.getFullYear() === year &&
      candidate.getMonth() === month &&
      candidate.getDate() === day &&
      candidate.getHours() === hours &&
      candidate.getMinutes() === minutes
    ) {
      matches.push(ms);
    }
  }
  matches.sort((a, b) => a - b);
  return matches;
}

/**
 * UNIX seconds of the next local occurrence of `value` (`HH:MM`) after `now`: today if that
 * time is still ahead, otherwise tomorrow. Returns `null` for anything that is not a valid time.
 */
export function resolvePlanSendAt(value, now = new Date()) {
  const match = /^(\d{1,2}):(\d{2})$/.exec(String(value || "").trim());
  if (!match) return null;
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  if (hours > 23 || minutes > 59) return null;
  const nowMs = now.getTime();
  const nowOffset = now.getTimezoneOffset();
  for (let dayOffset = 0; dayOffset <= 7; dayOffset++) {
    const ref = new Date(now.getFullYear(), now.getMonth(), now.getDate() + dayOffset, 12, 0, 0, 0);
    const instants = localTimeInstantsOnDate(
      ref.getFullYear(),
      ref.getMonth(),
      ref.getDate(),
      hours,
      minutes,
      nowOffset,
    );
    const next = instants.find((ms) => ms > nowMs);
    if (next !== undefined) {
      return Math.floor(next / 1000);
    }
  }
  return null;
}

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

function clockIcon() {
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
    class: "composer-tool-icon",
  })) {
    svg.setAttribute(key, value);
  }
  const circle = document.createElementNS(ns, "circle");
  for (const [key, value] of Object.entries({ cx: "12", cy: "12", r: "10" })) circle.setAttribute(key, value);
  const hands = document.createElementNS(ns, "polyline");
  hands.setAttribute("points", "12 6 12 12 16 14");
  svg.append(circle, hands);
  return svg;
}

/**
 * Adds the "Plan for later" toolbar to the composer `form`. `isEnabled()` reports the host's
 * Planned messages setting. The returned controller tells the submit handler when to plan:
 * `isOpen()` while a time is being picked, `sendAtSecs()` for the picked time (`null` when the
 * time is invalid), `close()` after planning, and `sync()` when the setting changed.
 */
export function attachPlanToolbar(form, textarea, sendBtn, isEnabled) {
  let toolbar = null;
  let timeInput = null;
  let open = false;
  // What the toolbar shows: "hidden", "button", or "picker". Rebuilt only when this changes, so
  // focus moves and setting updates keep the picked time and the focused field.
  let mode = "hidden";

  const keepFocus = (event) => event.preventDefault();

  const buildButton = () => {
    const planBtn = el("button", "composer-tool");
    planBtn.type = "button";
    planBtn.setAttribute("aria-label", "Plan for later");
    planBtn.append(clockIcon(), el("span", "", "Plan for later"));
    // Keep the keyboard up: the tap must not blur the text field first.
    planBtn.addEventListener("pointerdown", keepFocus);
    planBtn.addEventListener("mousedown", keepFocus);
    planBtn.addEventListener("click", () => {
      open = true;
      render();
      timeInput?.focus();
    });
    return [planBtn];
  };

  const buildPicker = () => {
    const label = el("label", "composer-plan");
    label.append(clockIcon(), el("span", "", "Send at"));
    timeInput = document.createElement("input");
    timeInput.type = "time";
    timeInput.className = "composer-plan-time";
    timeInput.value = defaultPlanTime();
    timeInput.required = true;
    label.append(timeInput);
    const cancel = el("button", "composer-tool", "Cancel");
    cancel.type = "button";
    cancel.setAttribute("aria-label", "Send now instead");
    cancel.addEventListener("pointerdown", keepFocus);
    cancel.addEventListener("mousedown", keepFocus);
    cancel.addEventListener("click", () => {
      open = false;
      render();
      textarea.focus();
    });
    return [label, cancel];
  };

  const render = () => {
    if (!isEnabled()) open = false;
    const focused = document.activeElement === textarea;
    const next = !isEnabled() ? "hidden" : open ? "picker" : focused ? "button" : "hidden";
    sendBtn.textContent = next === "picker" ? "Plan" : "Send";
    if (next === mode) return;
    mode = next;
    timeInput = null;
    if (next === "hidden") {
      toolbar?.remove();
      toolbar = null;
      return;
    }
    if (!toolbar) {
      toolbar = el("div", "composer-toolbar");
      form.prepend(toolbar);
    }
    toolbar.replaceChildren(...(next === "picker" ? buildPicker() : buildButton()));
  };

  textarea.addEventListener("focus", render);
  // A tap outside the composer hides the toolbar unless a time is being picked.
  textarea.addEventListener("blur", () => queueMicrotask(render));

  return {
    isOpen: () => open,
    sendAtSecs: () => (open && timeInput ? resolvePlanSendAt(timeInput.value) : null),
    close() {
      open = false;
      render();
    },
    sync: render,
  };
}
