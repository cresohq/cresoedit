// Provider and account controls of an open chat, like the menus at the top of a desktop chat:
// the chat keeps its messages and continues with another provider or on another account (or on
// the stored API key). The choices come with the chat detail (`detail.switch`); hosts without
// it show no controls.

export const HISTORY_HINT = "Your next message includes recent chat history.";
export const BUSY_HINT = "Finish the current turn before switching providers.";

/** Switch options of `detail`, or `null` for archived chats and hosts that send none. */
export function switchOptions(detail) {
  if (!detail || detail.summary?.archived) return null;
  return detail.switch || null;
}

/** Label of the account control: the chat's account, and whether it runs on the API key. */
export function accountLabel(detail) {
  const options = switchOptions(detail);
  const current = options?.accounts?.find((account) => account.current);
  const name = current?.label || detail?.summary?.profile_label || "Account";
  return options?.api_key?.uses_api_key ? `${name} · API key` : name;
}

/** Whether the account control opens a list (other accounts or the sign-in / API key choice). */
export function hasAccountChoice(options) {
  return Boolean(options && ((options.accounts?.length ?? 0) > 0 || options.api_key));
}

/**
 * Rows of the account sheet: the accounts, then for Claude Code accounts "Account sign-in" and
 * the API key. `body` is what a tap sends to the host; the current row sends nothing.
 */
export function accountRows(options) {
  if (!options) return [];
  const rows = (options.accounts || []).map((account) => ({
    label: account.label,
    current: account.current,
    disabled: false,
    body: account.current ? null : { profile_id: account.id },
  }));
  const key = options.api_key;
  if (key) {
    rows.push(
      {
        label: "Account sign-in",
        current: !key.uses_api_key,
        disabled: false,
        section: "Sign-in",
        body: key.uses_api_key ? { use_api_key: false } : null,
      },
      {
        label: key.key_label || "API key",
        current: key.uses_api_key,
        disabled: !key.key_available && !key.uses_api_key,
        body: key.uses_api_key ? null : { use_api_key: true },
      },
    );
  }
  return rows;
}

/** Rows of the provider sheet: every enabled, installed provider except the chat's own. */
export function providerRows(options) {
  return (options?.providers || []).map((choice) => ({
    label: choice.label,
    provider: choice.provider,
  }));
}

/** Hint under the provider control. */
export function providerHint(options) {
  return options?.can_switch ? HISTORY_HINT : BUSY_HINT;
}

/**
 * Fills `slot` with the provider and account controls of `detail` (empty when it has none).
 * `ui` provides `el`, `showSheet`, `closeSheet`, `showToast`, `switchAccount(body)`, and
 * `switchProvider(provider)`; the two switches return promises that reject with the host's
 * reason.
 */
export function fillSwitchSlot(slot, detail, ui) {
  slot.replaceChildren();
  const options = switchOptions(detail);
  if (!options) return;
  const bar = ui.el("div", "chat-switch-bar");
  const providers = providerRows(options);
  const providerName = detail.summary.provider_label || "Provider";
  if (providers.length > 0) {
    bar.append(
      chipButton(ui, `${providerName} ▾`, options.can_switch, providerHint(options), () =>
        openProviderSheet(detail, options, ui),
      ),
    );
  } else {
    bar.append(ui.el("span", "chat-switch-name", providerName));
  }
  if (hasAccountChoice(options)) {
    const busy = options.can_switch ? "Switch account" : BUSY_HINT;
    bar.append(
      chipButton(ui, `${accountLabel(detail)} ▾`, options.can_switch, busy, () =>
        openAccountSheet(options, ui),
      ),
    );
  } else if (detail.summary.profile_label) {
    bar.append(ui.el("span", "chat-switch-name", accountLabel(detail)));
  }
  slot.append(bar);
}

function chipButton(ui, label, enabled, title, onClick) {
  const button = ui.el("button", "chat-switch-chip", label);
  button.type = "button";
  button.title = title;
  button.disabled = !enabled;
  button.addEventListener("click", onClick);
  return button;
}

function sheetWithTitle(ui, title) {
  const sheet = ui.el("div", "sheet");
  const header = ui.el("div", "sheet-header");
  header.append(ui.el("div", "sheet-title", title));
  const close = ui.el("button", "icon-btn", "✕");
  close.addEventListener("click", ui.closeSheet);
  header.append(close);
  sheet.append(header);
  return sheet;
}

function choiceRow(ui, label, current, disabled, onPick) {
  const row = ui.el("button", "chat-switch-row");
  row.type = "button";
  row.disabled = disabled;
  row.append(ui.el("span", "", label), ui.el("span", "chat-switch-check", current ? "✓" : ""));
  if (current) row.setAttribute("aria-current", "true");
  row.addEventListener("click", onPick);
  return row;
}

/** Runs one switch: rows stay disabled while it runs, the host's reason is shown on failure. */
async function runSwitch(sheet, ui, send, done) {
  const rows = [...sheet.querySelectorAll("button.chat-switch-row")];
  for (const row of rows) row.disabled = true;
  try {
    await send();
  } catch (err) {
    ui.showToast(err?.message || "Could not switch", "error");
    ui.closeSheet();
    return;
  }
  ui.closeSheet();
  ui.showToast(done, "turn_completed");
}

function openAccountSheet(options, ui) {
  const sheet = sheetWithTitle(ui, "Account");
  for (const row of accountRows(options)) {
    if (row.section) sheet.append(ui.el("div", "field-label", row.section));
    sheet.append(
      choiceRow(ui, row.label, row.current, row.disabled, () => {
        if (!row.body) {
          ui.closeSheet();
          return;
        }
        runSwitch(sheet, ui, () => ui.switchAccount(row.body), `Switched to ${row.label}`);
      }),
    );
  }
  ui.showSheet(sheet);
}

function openProviderSheet(detail, options, ui) {
  const sheet = sheetWithTitle(ui, "Provider");
  const current = detail.summary.provider_label || "Current provider";
  sheet.append(choiceRow(ui, current, true, false, ui.closeSheet));
  for (const row of providerRows(options)) {
    sheet.append(
      choiceRow(ui, row.label, false, false, () =>
        runSwitch(sheet, ui, () => ui.switchProvider(row.provider), `Switched to ${row.label}`),
      ),
    );
  }
  sheet.append(ui.el("div", "chat-switch-hint", HISTORY_HINT));
  ui.showSheet(sheet);
}
