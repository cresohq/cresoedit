import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");
const css = read("../web/styles.css");
function rule(selector) {
  const block = css.split("\n" + selector + " {")[1];
  assert.ok(block, selector);
  return block.split("}")[0];
}

test("only inline code and file references get a pill", () => {
  assert.doesNotMatch(css, /\.md-body\s+code\s*\{/);
  const inline = rule(".md-body code:not(pre > code)");
  assert.match(inline, /background: var\(--surface-elevated\)/);
  assert.match(inline, /border-radius: 4px/);
  assert.match(inline, /padding: 1px 5px/);
  for (const selector of [".md-code-block pre", ".md-code-block pre code"]) {
    assert.doesNotMatch(rule(selector), /background|color:/);
  }
});

function luminance(hex) {
  const [r, g, b] = hex.match(/../g).map(pair => {
    const value = parseInt(pair, 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

test("code and headers retain readable contrast in light and dark themes", () => {
  for (const selector of [".md-code-block", ".md-code-header"]) {
    assert.match(rule(selector), /color: var\(--text\)/);
  }
  assert.match(rule(".md-code-block"), /background: var\(--surface\)/);
  assert.match(rule(".md-code-header"), /background: var\(--surface-elevated\)/);
  const palettes = css.split("}").slice(0, 2).map(block =>
    ["text", "surface", "surface-elevated"].map(key =>
      block.split("--" + key + ": #")[1].slice(0, 6)));
  for (const theme of ["sand", "daylight"]) {
    const { colors } = JSON.parse(read("../../creso-ui/themes/creso-" + theme + ".json")).themes[0];
    palettes.push(["foreground", "background", "muted.background"].map(key => colors[key].slice(1)));
  }
  for (const [text, ...surfaces] of palettes) {
    for (const surface of surfaces) {
      const [dark, light] = [text, surface].map(luminance).sort((a, b) => a - b);
      assert.ok((light + 0.05) / (dark + 0.05) >= 4.5, text + " on " + surface);
    }
  }
});
