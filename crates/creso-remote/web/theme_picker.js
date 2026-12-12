// The "Choose" list in Settings: every theme installed in CresoEdit, grouped into dark and light,
// with a few color swatches each.

import { groupThemes } from "/host_theme.js";

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

function themeRow(theme, { chosenId, desktopId, onPick }) {
  const row = el("button", `theme-row${theme.id === chosenId ? " active" : ""}`);
  row.type = "button";
  const swatches = el("span", "theme-swatches");
  for (const color of [theme.background, theme.surface, theme.accent, theme.text]) {
    const swatch = el("span", "theme-swatch");
    swatch.style.background = color;
    swatches.append(swatch);
  }
  row.append(swatches, el("span", "theme-row-name", theme.name || theme.id));
  if (theme.id === desktopId) row.append(el("span", "theme-row-tag", "Desktop"));
  row.addEventListener("click", () => onPick(theme));
  return row;
}

/**
 * Builds the theme list. `themes` is the desktop's list (`null` while it loads), `chosenId` the
 * theme picked on the phone, and `desktopId` the theme the desktop shows right now.
 */
export function buildThemePicker(themes, { chosenId, desktopId, onPick }) {
  const box = el("div", "theme-picker");
  if (themes === null) {
    box.append(el("div", "chat-card-meta", "Loading themes…"));
    return box;
  }
  const groups = groupThemes(themes);
  if (!groups.dark.length && !groups.light.length) {
    box.append(el("div", "chat-card-meta", "CresoEdit sent no themes. Update CresoEdit on the computer."));
    return box;
  }
  for (const [key, label] of [
    ["dark", "Dark"],
    ["light", "Light"],
  ]) {
    if (!groups[key].length) continue;
    box.append(el("div", "theme-group-label", label));
    for (const theme of groups[key]) {
      box.append(themeRow(theme, { chosenId, desktopId, onPick }));
    }
  }
  return box;
}
