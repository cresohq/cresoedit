import assert from "node:assert/strict";
import { test } from "node:test";

import {
  THEME_VARIABLES,
  groupThemes,
  hostThemeVariables,
  parseThemeMode,
  refreshChosenTheme,
  resolveAppearance,
  validHostTheme,
} from "../web/host_theme.js";

const oneDark = {
  id: "creso-one-dark",
  name: "Creso One Dark",
  dark: true,
  background: "#21252B",
  surface: "#282C34",
  surface_elevated: "#30333D",
  surface_hover: "#3A3F4B",
  border: "#3E4452",
  text: "#ABB2BF",
  text_muted: "#7F848E",
  accent: "#61AFEF",
  accent_text: "#000000",
  ok: "#8CC265",
  warn: "#D19A66",
  danger: "#E05561",
};

test("desktop is the default mode and saved modes are kept", () => {
  assert.equal(parseThemeMode(null), "desktop");
  assert.equal(parseThemeMode("sepia"), "desktop");
  for (const mode of ["desktop", "system", "theme"]) {
    assert.equal(parseThemeMode(mode), mode);
  }
  assert.equal(parseThemeMode("dark"), "desktop");
  assert.equal(parseThemeMode("light"), "desktop");
});

test("desktop mode paints the desktop theme's colors", () => {
  const look = resolveAppearance("desktop", oneDark, null, true);
  assert.equal(look.scheme, "dark");
  assert.equal(look.barColor, "#21252B");
  assert.equal(look.variables["--bg"], "#21252B");
  assert.equal(look.variables["--accent"], "#61AFEF");
  assert.deepEqual(Object.keys(look.variables).sort(), [...THEME_VARIABLES].sort());
});

test("a light desktop theme uses the light base and accent text on the user bubble", () => {
  const light = { ...oneDark, dark: false, accent: "#4F46E5", accent_text: "#FFFFFF" };
  const look = resolveAppearance("desktop", light, null, false);
  assert.equal(look.scheme, "light");
  assert.equal(look.variables["--user-bubble"], "#4F46E5");
  assert.equal(look.variables["--user-bubble-text"], "#FFFFFF");
});

test("desktop mode without a usable desktop theme follows the phone", () => {
  assert.deepEqual(resolveAppearance("desktop", null, oneDark, true), {
    scheme: "light",
    variables: null,
    barColor: "#f4f6f9",
  });
  const injected = { ...oneDark, accent: "red; background: url(x)" };
  assert.equal(validHostTheme(injected), null);
  assert.equal(resolveAppearance("desktop", injected, null, false).variables, null);
});

test("system mode ignores both themes", () => {
  assert.equal(resolveAppearance("system", oneDark, oneDark, true).scheme, "light");
  assert.equal(resolveAppearance("system", oneDark, oneDark, false).variables, null);
  assert.equal(resolveAppearance("system", oneDark, oneDark, false).barColor, "#0c0f14");
});

test("choose mode paints the theme picked on the phone, not the desktop's", () => {
  const paper = { ...oneDark, id: "creso-paper", dark: false, background: "#F7F4EC" };
  const look = resolveAppearance("theme", oneDark, paper, false);
  assert.equal(look.scheme, "light");
  assert.equal(look.variables["--bg"], "#F7F4EC");
  assert.equal(resolveAppearance("theme", oneDark, null, true).variables, null);
});

test("theme list is grouped into dark and light and drops broken entries", () => {
  const paper = { ...oneDark, id: "creso-paper", dark: false };
  const broken = { ...oneDark, id: "broken", accent: "nope" };
  const noId = { ...oneDark, id: "" };
  const groups = groupThemes([oneDark, paper, broken, noId]);
  assert.deepEqual(
    groups.dark.map((t) => t.id),
    ["creso-one-dark"],
  );
  assert.deepEqual(
    groups.light.map((t) => t.id),
    ["creso-paper"],
  );
  assert.deepEqual(groupThemes(undefined), { dark: [], light: [] });
});

test("a chosen theme picks up new colors from a fresh list", () => {
  const updated = { ...oneDark, accent: "#FF0000" };
  assert.equal(refreshChosenTheme(oneDark, [updated]).accent, "#FF0000");
  assert.equal(refreshChosenTheme(oneDark, []), oneDark, "kept when the theme is gone");
  assert.equal(refreshChosenTheme(null, [updated]), null);
});

test("soft colors are mixed from the theme colors", () => {
  const vars = hostThemeVariables(oneDark);
  assert.equal(vars["--ok-soft"], "color-mix(in srgb, #8CC265 16%, transparent)");
});
