import assert from "node:assert/strict";
import { test } from "node:test";

import {
  accountNote,
  ageText,
  currentLimit,
  fillUsageLine,
  formatCountdown,
  groupAccounts,
  limitParts,
  resetText,
  tightestLimit,
  usageLevel,
} from "../web/usage.js";

const now = Math.floor(new Date(2026, 11, 21, 10, 0).getTime() / 1000);
const limit = { label: "5h Window", short_label: "5h", used_percent: 61.6, resets_at: now + 8040 };

test("colors change at 70% and 90% like on the desktop", () => {
  assert.deepEqual([0, 69.9, 70, 89.9, 90, 100].map(usageLevel), [
    "ok",
    "ok",
    "warn",
    "warn",
    "danger",
    "danger",
  ]);
});

test("countdowns use the desktop's format", () => {
  const texts = [30, 45 * 60, 7200, 8040, 86400, 3 * 86400 + 6 * 3600, -5].map((secs) =>
    formatCountdown(now + secs, now),
  );
  assert.deepEqual(texts, ["now", "45m", "2h", "2h 14m", "1d", "3d 6h", "now"]);
});

test("the chat line names window, share, and time left", () => {
  assert.deepEqual(limitParts(limit, now), ["5h 62%", " (2h 14m)"]);
  assert.deepEqual(limitParts({ ...limit, resets_at: null }, now), ["5h 62%", ""]);
});

test("a window is empty again once its reset has passed", () => {
  assert.equal(currentLimit(limit, now), limit);
  const elapsed = currentLimit(limit, limit.resets_at);
  assert.deepEqual(limitParts(elapsed, limit.resets_at), ["5h 0%", ""]);
});

test("the most used limit keeps its reset time on a narrow phone", () => {
  assert.equal(tightestLimit([{ used_percent: 62 }, { used_percent: 91 }, { used_percent: 74 }]), 1);
  assert.equal(tightestLimit([{ used_percent: 5 }]), 0);
});

test("the reset shows the local clock time and the day when it is not today", () => {
  assert.equal(resetText(limit, now), "Resets in 2h 14m · 12:14");
  assert.match(resetText({ ...limit, resets_at: now + 2 * 86400 }, now), /^Resets in 2d · .*23.* 10:00$/);
  assert.equal(resetText({ ...limit, resets_at: null }, now), null);
});

test("ages are rounded down", () => {
  assert.deepEqual([null, 5, 130, 7300].map(ageText), [
    null,
    "Updated just now",
    "Updated 2 min ago",
    "Updated 2 h ago",
  ]);
});

test("accounts without limits say why", () => {
  const account = { limits: [], refreshing: false, problem: "no_data" };
  assert.equal(accountNote(account), "No usage data");
  assert.equal(accountNote({ ...account, problem: "not_signed_in" }), "Not signed in");
  assert.equal(accountNote({ ...account, refreshing: true }), "Reading…");
  assert.equal(accountNote({ ...account, limits: [limit] }), null);
});

test("accounts are grouped by provider in the host's order", () => {
  const accounts = [
    { provider: "codex", provider_label: "Codex", account_label: "A" },
    { provider: "codex", provider_label: "Codex", account_label: "B" },
    { provider: "claude", provider_label: "Claude Code", account_label: "C" },
  ];
  const groups = groupAccounts(accounts).map((g) => [g.label, g.accounts.length]);
  assert.deepEqual(groups, [
    ["Codex", 2],
    ["Claude Code", 1],
  ]);
});

test("the chat line keeps its button while a chat streams", (t) => {
  t.mock.method(globalThis, "setInterval", () => 1);
  globalThis.requestAnimationFrame = () => {};
  t.after(() => delete globalThis.requestAnimationFrame);
  let draws = 0;
  const el = () => ({
    children: [],
    classList: { add() {}, remove() {} },
    addEventListener() {},
    append() {},
    replaceChildren(...nodes) {
      draws += 1;
      this.children = nodes;
    },
  });
  const slot = el();
  const detail = (percent) => ({ usage_limits: [{ ...limit, used_percent: percent, resets_at: null }] });
  fillUsageLine(slot, detail(40), { el });
  const [button] = slot.children;
  const drawn = draws;
  fillUsageLine(slot, detail(40), { el });
  assert.equal(draws, drawn, "an unchanged update redraws nothing");
  fillUsageLine(slot, detail(50), { el });
  assert.equal(slot.children[0], button);
  assert.ok(draws > drawn);
  fillUsageLine(slot, { usage_limits: [] }, { el });
  assert.deepEqual(slot.children, []);
});
