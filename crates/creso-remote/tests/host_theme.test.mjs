import assert from "node:assert/strict";
import { test } from "node:test";

import {
  THEME_VARIABLES,
  hostThemeVariables,
  parseThemeMode,
  resolveAppearance,
  validHostTheme,
} from "../web/host_theme.js";

const oneDark = {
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
  for (const mode of ["desktop", "system", "dark", "light"]) {
    assert.equal(parseThemeMode(mode), mode);
  }
});

test("desktop mode paints the desktop theme's colors", () => {
  const look = resolveAppearance("desktop", oneDark, true);
  assert.equal(look.scheme, "dark");
  assert.equal(look.barColor, "#21252B");
  assert.equal(look.variables["--bg"], "#21252B");
  assert.equal(look.variables["--accent"], "#61AFEF");
  assert.deepEqual(Object.keys(look.variables).sort(), [...THEME_VARIABLES].sort());
});

test("a light desktop theme uses the light base and accent text on the user bubble", () => {
  const light = { ...oneDark, dark: false, accent: "#4F46E5", accent_text: "#FFFFFF" };
  const look = resolveAppearance("desktop", light, false);
  assert.equal(look.scheme, "light");
  assert.equal(look.variables["--user-bubble"], "#4F46E5");
  assert.equal(look.variables["--user-bubble-text"], "#FFFFFF");
});

test("desktop mode without a usable desktop theme follows the phone", () => {
  assert.deepEqual(resolveAppearance("desktop", null, true), {
    scheme: "light",
    variables: null,
    barColor: "#f4f6f9",
  });
  const injected = { ...oneDark, accent: "red; background: url(x)" };
  assert.equal(validHostTheme(injected), null);
  assert.equal(resolveAppearance("desktop", injected, false).variables, null);
});

test("fixed and system modes ignore the desktop theme", () => {
  assert.equal(resolveAppearance("light", oneDark, false).scheme, "light");
  assert.equal(resolveAppearance("dark", oneDark, true).variables, null);
  assert.equal(resolveAppearance("system", oneDark, true).scheme, "light");
  assert.equal(resolveAppearance("system", oneDark, false).barColor, "#0c0f14");
});

test("soft colors are mixed from the theme colors", () => {
  const vars = hostThemeVariables(oneDark);
  assert.equal(vars["--ok-soft"], "color-mix(in srgb, #8CC265 16%, transparent)");
});
