// The form that creates or edits a routine. What was typed stays until it is saved or the user
// discards it: a refused or unanswered save only shows why.

import { findThinking, thinkingLevels } from "./chat_choice.js";
import {
  QUICK_CHOICES,
  UNITS,
  WEEKDAYS,
  formValues,
  isChanged,
  otherTimeZone,
  pickProvider,
  pickQuick,
  quickLabel,
  routineFields,
  toggleWeekday,
} from "./routine_form.js";
import { isUnanswered, newRequestId, sendWithRetry } from "./send_guard.js";

const FULL_AUTO_WARNING =
  "Routines run agents in full-auto mode: at the set times they run commands, edit files, and push branches without asking you. Commands run with your permissions and can be dangerous. Only use routines on repositories and prompts you trust.";
const FULL_AUTO_REMEMBERED =
  "This confirmation is remembered for this project (shared with Creso Pilot). You can revoke it in Settings → Creso Pilot on the computer.";
export const APPROVALS_OFF =
  "Allow remote approvals is off in CresoEdit (Settings → Remote). Routines run agents without asking, so from here you can only pause, stop, and delete them.";

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

function button(className, text, onClick) {
  const node = el("button", className, text);
  node.type = "button";
  node.addEventListener("click", onClick);
  return node;
}

/** Why a request about a routine failed, for the user. */
export function routineProblem(err) {
  if (err.status === 403) return APPROVALS_OFF;
  if (isUnanswered(err)) return "No answer from CresoEdit. Check the connection and try again.";
  return err.message;
}

/**
 * Opens the form for routine `routineId`, or for a new one (`null`).
 *
 * `providers` are the project's agents (`ProviderOptionDto`). `show(sheet)` puts the sheet on
 * screen so that only `close()` removes it, and `saved()` runs after the routine was saved.
 */
export function openRoutineSheet({ api, workspaceId, routineId, providers, show, close, saved }) {
  const sheet = el("form", "sheet sheet-full routine-sheet");
  sheet.noValidate = true;
  show(sheet);
  const load = async () => {
    // Also takes "Try again" away, so it cannot load twice.
    sheet.replaceChildren(el("div", "empty-state", "Loading…"));
    try {
      const dto = routineId
        ? await api.routineForm(workspaceId, routineId)
        : await api.newRoutineForm(workspaceId);
      if (sheet.isConnected) buildForm(sheet, dto, { api, workspaceId, providers, close, saved });
    } catch (err) {
      const again = button("btn btn-primary flex-1", "Try again", load);
      const actions = el("div", "confirm-actions");
      actions.append(button("btn btn-secondary flex-1", "Close", close), again);
      sheet.replaceChildren(el("div", "routine-problem", routineProblem(err)), actions);
    }
  };
  return load();
}

function buildForm(sheet, dto, { api, workspaceId, providers, close, saved }) {
  const start = formValues(dto);
  let values = start;
  // What is saved: a routine of the computer (with the version it was opened as) or a new one.
  let target = { id: dto.id, version: dto.version };
  let confirmed = dto.full_auto_confirmed;
  // The user pressed "I understand" in this form. Only that is sent as a confirmation: when the
  // project's was revoked since, the computer asks again.
  let agreed = false;
  let requestId = newRequestId();
  let busy = false;
  let catalog = null;
  let catalogFor = null;

  const title = el("div", "sheet-title", target.id ? "Edit routine" : "New routine");
  const header = el("div", "sheet-header");
  const leave = button("icon-btn", "✕", () => (isChanged(start, values) ? askToDiscard() : close()));
  leave.setAttribute("aria-label", "Close");
  header.append(title, leave);

  const schedule = el("div", "sheet-fields");
  const agent = el("div", "sheet-fields");
  const footer = el("div", "sheet-fields");
  // Turned off as a whole while a save is on its way, so nothing typed then gets lost.
  const fields = el("fieldset", "routine-fields");
  fields.append(
    textField("Name", "name", "e.g. Triage new issues"),
    promptField(),
    schedule,
    agent,
    folderField(),
    catchUpField(),
  );
  sheet.replaceChildren(header, fields, footer);
  drawSchedule();
  drawAgent();
  drawFooter();
  loadModels();
  sheet.addEventListener("submit", (event) => {
    event.preventDefault();
    save();
  });

  function set(change) {
    values = { ...values, ...change };
  }

  // Fields

  function labeled(text, control, hint = "") {
    const label = el("label", "field-label", text);
    label.append(control);
    if (hint) label.append(el("span", "field-hint", hint));
    return label;
  }

  /** A group of buttons: a `label` element would press the first one when its text is tapped. */
  function group(text, control, hint = "") {
    const box = el("div", "field-label", text);
    box.setAttribute("role", "group");
    box.setAttribute("aria-label", text);
    box.append(control);
    if (hint) box.append(el("span", "field-hint", hint));
    return box;
  }

  function input(type, key, attributes = {}) {
    const node = el("input", "text-input");
    node.type = type;
    node.value = values[key];
    for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
    node.addEventListener("input", () => set({ [key]: node.value }));
    return node;
  }

  function textField(text, key, placeholder) {
    return labeled(text, input("text", key, { placeholder, autocomplete: "off" }));
  }

  function numberInput(key, label) {
    return input("text", key, { inputmode: "numeric", autocomplete: "off", "aria-label": label });
  }

  function promptField() {
    const area = el("textarea", "textarea-input");
    area.rows = 6;
    area.placeholder = "What the agent does on every run, e.g. Triage the issues opened since the last run.";
    area.value = values.prompt;
    area.addEventListener("input", () => set({ prompt: area.value }));
    return labeled("Prompt", area);
  }

  function choices(entries, isChosen, onPick) {
    const row = el("div", "choice-row");
    for (const [id, text] of entries) {
      const choice = button(`choice${isChosen(id) ? " active" : ""}`, text, () => onPick(id));
      choice.setAttribute("aria-pressed", String(isChosen(id)));
      row.append(choice);
    }
    return row;
  }

  function select(entries, chosen, onPick) {
    const wrap = el("div", "select-wrap");
    const node = el("select", "select-input");
    for (const [value, text] of entries) {
      const option = el("option", "", text);
      option.value = value;
      option.selected = value === chosen;
      node.append(option);
    }
    node.addEventListener("change", () => onPick(node.value));
    wrap.append(node, el("span", "select-chevron", "▾"));
    return wrap;
  }

  // Schedule

  function drawSchedule() {
    const pick = (next) => {
      values = next;
      drawSchedule();
    };
    const repeat = choices(
      QUICK_CHOICES.map((choice) => [choice, quickLabel(values, choice)]),
      (choice) => choice === values.quick,
      (choice) => pick(pickQuick(values, choice)),
    );
    const zone = otherTimeZone(dto.time_zone, dto.utc_offset_secs);
    const note = zone
      ? `Time and dates are those of the computer (${zone}), not of this phone. Today is ${dto.today} there.`
      : "";
    const parts = [group("Repeat", repeat), labeled("At", input("time", "time"), note)];
    if (values.quick === "custom") {
      const every = el("div", "field-row");
      const unit = select(
        UNITS.map((name) => [name, name]),
        values.unit,
        (name) => pick({ ...values, unit: name }),
      );
      unit.querySelector("select").setAttribute("aria-label", "Unit");
      every.append(numberInput("every", "Repeat every"), unit);
      parts.push(group("Repeat every", every));
      if (values.unit === "weeks") {
        const days = choices(
          WEEKDAYS.map((day) => [day.id, day.short]),
          (id) => values.weekdays.includes(id),
          (id) => pick(toggleWeekday(values, id)),
        );
        parts.push(group("On", days));
      }
      if (values.unit === "months") {
        const day = numberInput("monthDay", "Day of the month");
        parts.push(labeled("On day", day, "Short months: their last day."));
      }
      parts.push(labeled("Starts", input("date", "start")));
      const ends = choices(
        [
          ["never", "Never"],
          ["on", "On a date"],
          ["after", "After N runs"],
        ],
        (id) => id === values.ends,
        (id) => pick({ ...values, ends: id }),
      );
      parts.push(group("Ends", ends));
      if (values.ends === "on") parts.push(labeled("End date", input("date", "endDate")));
      if (values.ends === "after") parts.push(labeled("Runs", numberInput("endRuns", "Runs")));
    }
    schedule.replaceChildren(...parts);
  }

  // Agent

  function drawAgent() {
    const usable = providers.filter((p) => p.installed);
    const current = providers.find((p) => p.provider === values.provider);
    const agents = usable.map((p) => [p.provider, p.display_name]);
    if (!usable.includes(current)) {
      agents.unshift([values.provider, `${current?.display_name || values.provider} (not available)`]);
    }
    const pickAgent = (provider) => {
      values = pickProvider(values, provider);
      drawAgent();
      loadModels();
    };
    const accounts = (current?.profiles || []).filter((p) => p.id).map((p) => [p.id, p.label]);
    if (values.profileId && !accounts.some(([id]) => id === values.profileId)) {
      accounts.push([values.profileId, "Removed account"]);
    }
    const models = (catalog?.models || []).map((m) => [m.id, m.label || m.id]);
    // A saved model stays selectable even when the agent does not report it.
    if (values.model && !models.some(([id]) => id === values.model)) {
      models.push([values.model, values.model]);
    }
    const pickModel = (id) => {
      const levels = thinkingLevels(catalog, id);
      const keeps = !values.thinking || findThinking(levels, values.thinking) >= 0;
      set({ model: id || null, thinking: keeps ? values.thinking : null });
      drawAgent();
    };
    const parts = [
      labeled("Agent", select(agents, values.provider, pickAgent)),
      labeled(
        "Account",
        select([["", "Active account"], ...accounts], values.profileId || "", (id) => set({ profileId: id || null })),
      ),
      labeled(
        "Model",
        select([["", "Default model"], ...models], values.model || "", pickModel),
        catalogFor === values.provider ? "" : "Loading models…",
      ),
    ];
    const levels = [...thinkingLevels(catalog, values.model || "")];
    let level = findThinking(levels, values.thinking);
    if (values.thinking && level < 0) level = levels.push({ ...values.thinking, label: values.thinking.value }) - 1;
    if (levels.length > 0) {
      const pickLevel = (index) => {
        const picked = levels[Number(index)];
        set({ thinking: index === "" ? null : { option: picked.option, value: picked.value } });
      };
      const entries = [["", "Default"], ...levels.map((l, index) => [String(index), l.label])];
      parts.push(labeled("Thinking level", select(entries, level < 0 ? "" : String(level), pickLevel)));
    }
    agent.replaceChildren(...parts);
  }

  /** Loads the models of the picked agent. Without an answer its default stays usable. */
  async function loadModels() {
    const asked = values.provider;
    catalog = null;
    catalogFor = null;
    let loaded = null;
    try {
      loaded = await api.providerModels(workspaceId, asked);
    } catch {
      // The form keeps working with the default model.
    }
    if (values.provider !== asked || !sheet.isConnected) return;
    catalog = loaded;
    catalogFor = asked;
    drawAgent();
  }

  // Each run

  function folderField() {
    const box = el("div");
    const hints = {
      project: "The agent works in the project folder itself.",
      worktree:
        "Each run starts a fresh worktree from the latest base branch, like a Pilot issue. The previous run's worktree is replaced; its commits stay on its branch.",
    };
    const draw = () => {
      const row = choices(
        [
          ["project", "Project folder"],
          ["worktree", "Own worktree"],
        ],
        (id) => id === values.folder,
        (id) => {
          set({ folder: id });
          draw();
        },
      );
      box.replaceChildren(group("Works in", row, hints[values.folder]));
    };
    draw();
    return box;
  }

  function catchUpField() {
    const label = el("label", "check-row");
    const check = el("input");
    check.type = "checkbox";
    check.checked = values.catchUp;
    check.addEventListener("change", () => set({ catchUp: check.checked }));
    const text = el("span", "check-text", "Catch up a missed run");
    text.append(
      el(
        "span",
        "field-hint",
        "On: when CresoEdit starts after missed times, the routine runs once. Off: missed times are skipped.",
      ),
    );
    label.append(check, text);
    return label;
  }

  // Saving

  /** The Save button, below `problem` and next to a way out of a conflict (`fix`). */
  function drawFooter(problem = "", fix = null) {
    fields.disabled = busy;
    const parts = [];
    if (problem) {
      const box = el("div", "routine-problem", problem);
      box.setAttribute("role", "alert");
      parts.push(box);
    }
    if (fix) parts.push(button("btn btn-secondary", fix.label, fix.run));
    const submit = el("button", "btn btn-primary", busy ? "Saving…" : "Save");
    submit.type = "submit";
    submit.disabled = busy;
    parts.push(submit);
    footer.replaceChildren(...parts);
    if (problem) footer.scrollIntoView({ block: "nearest" });
  }

  function ask(texts, cancel, confirm) {
    const actions = el("div", "confirm-actions");
    actions.append(cancel, confirm);
    footer.replaceChildren(...texts, actions);
    footer.scrollIntoView({ block: "nearest" });
  }

  function askToDiscard() {
    ask(
      [el("div", "routine-problem", "Discard what you changed?")],
      button("btn btn-secondary flex-1", "Keep editing", () => drawFooter()),
      button("btn btn-danger flex-1", "Discard", close),
    );
  }

  function askFullAuto() {
    ask(
      [
        el("strong", "", "Agents run without asking"),
        el("div", "routine-warning", FULL_AUTO_WARNING),
        el("div", "field-hint", FULL_AUTO_REMEMBERED),
      ],
      button("btn btn-secondary flex-1", "Cancel", () => drawFooter()),
      button("btn btn-danger flex-1", "I understand", () => {
        agreed = true;
        save();
      }),
    );
  }

  async function save() {
    if (busy) return;
    const { fields: sent, error } = routineFields(values);
    if (error) return drawFooter(error);
    if (!target.id && !confirmed && !agreed) return askFullAuto();
    busy = true;
    drawFooter();
    try {
      await sendWithRetry(() =>
        target.id
          ? api.editRoutine(workspaceId, target.id, { version: target.version, ...sent })
          : api.createRoutine(workspaceId, {
              request_id: requestId,
              confirm_full_auto: agreed,
              ...sent,
            }),
      );
      busy = false;
      // The user may have left the form and opened something else meanwhile.
      if (sheet.isConnected) close();
      saved();
    } catch (err) {
      busy = false;
      showRefusal(err);
    }
  }

  function showRefusal(err) {
    if (err.code === "confirm_full_auto") {
      confirmed = false;
      agreed = false;
      drawFooter();
      askFullAuto();
    } else if (err.code === "changed" && target.id) {
      drawFooter(`${err.message} What you typed is still here.`, { label: "Replace it with mine", run: replace });
    } else if (err.code === "changed" || err.code === "gone") {
      drawFooter(`${err.message} What you typed is still here.`, { label: "Save as a new routine", run: saveAsNew });
    } else {
      drawFooter(routineProblem(err));
    }
  }

  /** Saves over the newer version the user was told about. */
  async function replace() {
    if (busy) return;
    busy = true;
    drawFooter();
    try {
      target = { id: target.id, version: (await api.routineForm(workspaceId, target.id)).version };
      busy = false;
      await save();
    } catch (err) {
      busy = false;
      showRefusal(err);
    }
  }

  function saveAsNew() {
    target = { id: null, version: null };
    title.textContent = "New routine";
    requestId = newRequestId();
    return save();
  }
}
