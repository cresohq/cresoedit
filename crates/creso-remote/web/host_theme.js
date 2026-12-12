// Appearance of the companion: the desktop's current theme (Desktop), the phone's light or dark
// setting (System), or any theme installed in CresoEdit (Choose).

export const THEME_MODES = ["desktop", "system", "theme"];

/**
 * Where the mode is saved. A new key (the old one was `creso_remote_theme_mode`), so every phone
 * starts on Desktop once, whatever it picked before Desktop existed.
 */
export const THEME_MODE_KEY = "creso_remote_appearance";

const HEX = /^#(?:[0-9a-f]{6}|[0-9a-f]{8})$/i;
const COLOR_KEYS = [
  "background",
  "surface",
  "surface_elevated",
  "surface_hover",
  "border",
  "text",
  "text_muted",
  "accent",
  "accent_text",
  "ok",
  "warn",
  "danger",
];

/** Built-in page colors for the browser's `theme-color`. */
const BUILT_IN_BACKGROUND = { dark: "#0c0f14", light: "#f4f6f9" };

/** Every CSS variable a desktop theme sets; switching away removes them all. */
export const THEME_VARIABLES = [
  "--bg",
  "--surface",
  "--surface-elevated",
  "--surface-hover",
  "--border",
  "--text",
  "--text-muted",
  "--accent",
  "--accent-soft",
  "--accent-text",
  "--user-bubble",
  "--user-bubble-text",
  "--ok",
  "--ok-soft",
  "--warn",
  "--warn-soft",
  "--danger",
  "--danger-soft",
];

/**
 * Returns the saved mode, or `"desktop"` when nothing (or something unknown) was saved.
 */
export function parseThemeMode(saved) {
  return THEME_MODES.includes(saved) ? saved : "desktop";
}

/** Returns `theme` when it is a desktop theme with only hex colors, otherwise `null`. */
export function validHostTheme(theme) {
  if (!theme || typeof theme !== "object") return null;
  return COLOR_KEYS.every((key) => typeof theme[key] === "string" && HEX.test(theme[key]))
    ? theme
    : null;
}

function soft(color, percent) {
  return `color-mix(in srgb, ${color} ${percent}%, transparent)`;
}

/** CSS variables that paint the companion in the desktop theme's colors. */
export function hostThemeVariables(theme) {
  const dark = Boolean(theme.dark);
  return {
    "--bg": theme.background,
    "--surface": theme.surface,
    "--surface-elevated": theme.surface_elevated,
    "--surface-hover": theme.surface_hover,
    "--border": theme.border,
    "--text": theme.text,
    "--text-muted": theme.text_muted,
    "--accent": theme.accent,
    "--accent-soft": soft(theme.accent, dark ? 14 : 12),
    "--accent-text": theme.accent_text,
    "--user-bubble": dark
      ? `color-mix(in srgb, ${theme.accent} 30%, ${theme.surface})`
      : theme.accent,
    "--user-bubble-text": dark ? theme.text : theme.accent_text,
    "--ok": theme.ok,
    "--ok-soft": soft(theme.ok, 16),
    "--warn": theme.warn,
    "--warn-soft": soft(theme.warn, 16),
    "--danger": theme.danger,
    "--danger-soft": soft(theme.danger, 16),
  };
}

/**
 * Decides what the page looks like. Returns the base scheme (`"dark"`/`"light"`), the CSS
 * variables to set on top of it (`null` for the built-in palette), and the browser bar color.
 * `hostTheme` is the desktop's current theme, `chosenTheme` the one picked on the phone. Without
 * a usable theme for the mode, the page follows the phone's setting.
 */
export function resolveAppearance(mode, hostTheme, chosenTheme, systemLight) {
  const picked = mode === "desktop" ? hostTheme : mode === "theme" ? chosenTheme : null;
  const theme = validHostTheme(picked);
  if (theme) {
    return {
      scheme: theme.dark ? "dark" : "light",
      variables: hostThemeVariables(theme),
      barColor: theme.background,
    };
  }
  const scheme = systemLight ? "light" : "dark";
  return { scheme, variables: null, barColor: BUILT_IN_BACKGROUND[scheme] };
}

/** Splits the desktop's theme list into dark and light themes, dropping unusable entries. */
export function groupThemes(themes) {
  const groups = { dark: [], light: [] };
  for (const theme of Array.isArray(themes) ? themes : []) {
    if (validHostTheme(theme) && typeof theme.id === "string" && theme.id) {
      groups[theme.dark ? "dark" : "light"].push(theme);
    }
  }
  return groups;
}

/**
 * Returns the newest colors of the chosen theme from a fresh theme list (a theme file may have
 * changed on the desktop), or the cached colors when the list no longer has it.
 */
export function refreshChosenTheme(chosen, themes) {
  if (!chosen?.id || !Array.isArray(themes)) return chosen;
  const fresh = themes.find((theme) => theme?.id === chosen.id);
  return validHostTheme(fresh) ? fresh : chosen;
}
