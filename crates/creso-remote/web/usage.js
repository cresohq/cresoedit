// Usage limits of the agent accounts: the button above an open chat (`detail.usage_limits`) and
// the Usage sheet with every account (`GET /api/v1/usage`). The host answers at once and marks
// accounts it still reads as `refreshing`; the sheet asks again only while it is open and shows
// such an account.

const POLL_MS = 1000;
/** How often open countdowns and ages are redrawn (no request). */
const REDRAW_MS = 30000;

const nowSecs = () => Math.floor(Date.now() / 1000);

/** `limit` as of `now` (Unix seconds): empty again once its reset time has passed. */
export function currentLimit(limit, now) {
  if (limit.resets_at == null || limit.resets_at > now) return limit;
  return { ...limit, used_percent: 0, resets_at: null };
}

/** Same thresholds as the desktop chat footer. */
export function usageLevel(percent) {
  if (percent >= 90) return "danger";
  if (percent >= 70) return "warn";
  return "ok";
}

/** "now", "45m", "2h 14m", "3d 6h": time until `at`, like on the desktop. */
export function formatCountdown(at, now) {
  const mins = Math.floor(Math.max(0, at - now) / 60);
  if (mins < 1) return "now";
  if (mins < 60) return `${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return mins % 60 ? `${hours}h ${mins % 60}m` : `${hours}h`;
  const days = Math.floor(hours / 24);
  return hours % 24 ? `${days}d ${hours % 24}h` : `${days}d`;
}

/** "Resets in 2h 14m · 15:05", with the weekday when it is not today; `null` when unknown. */
export function resetText(limit, now) {
  if (limit.resets_at == null) return null;
  const when = new Date(limit.resets_at * 1000);
  const pad = (value) => String(value).padStart(2, "0");
  const time = `${pad(when.getHours())}:${pad(when.getMinutes())}`;
  const today = when.toDateString() === new Date(now * 1000).toDateString();
  const day = today
    ? ""
    : `${when.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" })} `;
  const left = formatCountdown(limit.resets_at, now);
  return `Resets ${left === "now" ? "now" : `in ${left}`} · ${day}${time}`;
}

/**
 * The limit shown above a chat, like in the desktop message box: always the 5-hour one when the
 * account has it. Otherwise the first, unless another limit is fuller and at least 70% used.
 */
export function headlineLimit(limits) {
  const fiveHours = limits.find((limit) => limit.short_label === "5h");
  if (fiveHours || limits.length === 0) return fiveHours ?? null;
  const [first] = limits;
  const fullest = limits.reduce((best, limit) =>
    limit.used_percent > best.used_percent ? limit : best,
  );
  return usageLevel(fullest.used_percent) === "ok" ? first : fullest;
}

/** Text of the button above a chat: "5h 62%". */
export function limitText(limit) {
  return `${limit.short_label} ${Math.round(limit.used_percent)}%`;
}

/** "Updated just now", "Updated 2 min ago", "Updated 3 h ago"; `null` without data. */
export function ageText(ageSecs) {
  if (ageSecs == null) return null;
  if (ageSecs < 60) return "Updated just now";
  if (ageSecs < 3600) return `Updated ${Math.floor(ageSecs / 60)} min ago`;
  return `Updated ${Math.floor(ageSecs / 3600)} h ago`;
}

/** What an account shows instead of bars, or `null` when it has limits. */
export function accountNote(account) {
  if (account.limits.length > 0) return null;
  if (account.refreshing) return "Reading…";
  return account.problem === "not_signed_in" ? "Not signed in" : "No usage data";
}

/** Accounts by provider, in the order the host sends them. */
export function groupAccounts(accounts) {
  const groups = new Map();
  for (const account of accounts) {
    if (!groups.has(account.provider)) {
      groups.set(account.provider, { label: account.provider_label, accounts: [] });
    }
    groups.get(account.provider).accounts.push(account);
  }
  return [...groups.values()];
}

const lines = new WeakMap(); // slot -> { detail, ui, button, key, timer }

/**
 * Fills `slot` with the chat's main limit; a tap opens the Usage sheet. It stays empty for
 * archived chats and without limits.
 */
export function fillUsageLine(slot, detail, ui) {
  const line = lines.get(slot) || { button: null, key: "", timer: null };
  line.detail = detail;
  line.ui = ui;
  lines.set(slot, line);
  drawLine(slot, line);
}

/**
 * Draws the button. It stays the same element while a chat streams, and its content is replaced
 * only when the text changes, so an update never swallows a tap or the focus.
 */
function drawLine(slot, line) {
  const { detail, ui } = line;
  const limits = detail.summary?.archived ? [] : detail.usage_limits || [];
  if (limits.length === 0) {
    clearInterval(line.timer);
    line.timer = null;
    line.button = null;
    line.key = "";
    slot.replaceChildren();
    return;
  }
  const now = nowSecs();
  const limit = headlineLimit(limits.map((raw) => currentLimit(raw, now)));
  const level = usageLevel(limit.used_percent);
  const text = limitText(limit);
  const key = `${level} ${text}`;
  if (key === line.key) return;
  line.key = key;

  if (!line.button) {
    line.button = ui.el("button");
    line.button.type = "button";
    line.button.title = "Usage Limits";
    line.button.addEventListener("click", () => openUsageSheet(line.ui));
    slot.replaceChildren(line.button);
  }
  line.button.className = `usage-line ${level}`;
  line.button.replaceChildren(ui.el("span", "usage-dot"), ui.el("span", "", text));
  line.timer ??= setInterval(() => {
    if (slot.isConnected) {
      drawLine(slot, line);
    } else {
      clearInterval(line.timer);
      line.timer = null;
    }
  }, REDRAW_MS);
}

function limitRow(ui, raw, now) {
  const limit = currentLimit(raw, now);
  const percent = Math.round(limit.used_percent);
  const row = ui.el("div", "usage-limit");
  const head = ui.el("div", "usage-limit-head");
  head.append(ui.el("span", "", limit.label), ui.el("span", "", `${percent}% used`));
  const bar = ui.el("div", `usage-bar ${usageLevel(limit.used_percent)}`);
  bar.setAttribute("role", "progressbar");
  bar.setAttribute("aria-label", limit.label);
  bar.setAttribute("aria-valuemin", "0");
  bar.setAttribute("aria-valuemax", "100");
  bar.setAttribute("aria-valuenow", String(percent));
  const reset = resetText(limit, now);
  bar.setAttribute("aria-valuetext", [`${percent}% used`, reset].filter(Boolean).join(", "));
  const fill = ui.el("div", "usage-bar-fill");
  fill.style.width = `${Math.min(100, Math.max(0, limit.used_percent))}%`;
  bar.append(fill);
  row.append(head, bar);
  if (reset) row.append(ui.el("div", "usage-meta", reset));
  return row;
}

function accountCard(ui, account, now, waitedSecs) {
  const card = ui.el("div", "usage-account");
  const head = ui.el("div", "usage-account-head");
  head.append(ui.el("strong", "", account.account_label));
  if (account.plan_label) head.append(ui.el("span", "chip", account.plan_label));
  card.append(head);
  for (const limit of account.limits) card.append(limitRow(ui, limit, now));
  const note = accountNote(account);
  if (note) {
    card.append(ui.el("div", "usage-meta", note));
  } else {
    const age = ageText(account.age_secs == null ? null : account.age_secs + waitedSecs);
    const text = [age, account.refreshing ? "Refreshing…" : null].filter(Boolean).join(" · ");
    if (text) card.append(ui.el("div", "usage-meta", text));
  }
  return card;
}

/**
 * Opens the Usage sheet. `ui` provides `el`, `showSheet`, `closeSheet`, and `load()` and
 * `refresh()`, which return promises of `{ accounts }`.
 */
export function openUsageSheet(ui) {
  const sheet = ui.el("div", "sheet usage-sheet");
  sheet.setAttribute("role", "dialog");
  sheet.setAttribute("aria-label", "Usage");
  const header = ui.el("div", "sheet-header");
  const refresh = ui.el("button", "btn btn-sm btn-secondary", "Refresh");
  refresh.type = "button";
  const close = ui.el("button", "icon-btn", "✕");
  close.setAttribute("aria-label", "Close");
  close.addEventListener("click", ui.closeSheet);
  const actions = ui.el("div", "top-bar-actions");
  actions.append(refresh, close);
  header.append(ui.el("div", "sheet-title", "Usage"), actions);
  const error = ui.el("div", "error-banner");
  error.setAttribute("role", "alert");
  error.hidden = true;
  const body = ui.el("div", "usage-body");
  body.append(ui.el("div", "empty-state", "Reading usage limits…"));
  sheet.append(header, error, body);

  let accounts = null;
  let receivedAt = 0;
  let busy = false;
  let timer = null;

  const draw = () => {
    const reading = busy || Boolean(accounts?.some((account) => account.refreshing));
    refresh.disabled = reading;
    refresh.textContent = reading ? "Refreshing…" : "Refresh";
    if (!accounts) return;
    if (accounts.length === 0) {
      body.replaceChildren(
        ui.el("div", "empty-state", "None of your agent accounts reports usage limits."),
      );
      return;
    }
    const now = nowSecs();
    const groups = groupAccounts(accounts).map((group) => {
      const section = ui.el("section", "usage-group");
      section.append(ui.el("h3", "field-label", group.label));
      for (const account of group.accounts) {
        section.append(accountCard(ui, account, now, now - receivedAt));
      }
      return section;
    });
    body.replaceChildren(...groups);
  };

  const schedule = () => {
    clearTimeout(timer);
    const reading = accounts?.some((account) => account.refreshing);
    timer = setTimeout(
      () => {
        if (!sheet.isConnected) return;
        if (reading) {
          run(ui.load);
        } else {
          draw();
          schedule();
        }
      },
      reading ? POLL_MS : REDRAW_MS,
    );
  };

  const run = async (request) => {
    try {
      const response = await request();
      accounts = response.accounts || [];
      receivedAt = nowSecs();
      error.hidden = true;
    } catch (err) {
      error.textContent = err?.message || "Could not read the usage limits.";
      error.hidden = false;
      if (!accounts) body.replaceChildren();
      // Stop asking; the last known values stay and Refresh tries again.
      accounts = accounts?.map((account) => ({ ...account, refreshing: false })) ?? null;
    }
    busy = false;
    if (!sheet.isConnected) return;
    draw();
    schedule();
  };

  refresh.addEventListener("click", () => {
    busy = true;
    draw();
    run(ui.refresh);
  });
  ui.showSheet(sheet);
  busy = true;
  draw();
  run(ui.load);
}
