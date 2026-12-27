import assert from "node:assert/strict";
import { test } from "node:test";

import { formatWhen, lastRunText, nextRunText, routineActions } from "../web/routines.js";

const secs = (date) => Math.floor(date.getTime() / 1000);
const now = new Date(2026, 11, 14, 10, 0);

test("dates near today use words", () => {
  assert.match(formatWhen(secs(new Date(2026, 11, 14, 8, 0)), now), /^Today /);
  assert.match(formatWhen(secs(new Date(2026, 11, 15, 8, 0)), now), /^Tomorrow /);
  assert.match(formatWhen(secs(new Date(2026, 11, 13, 8, 0)), now), /^Yesterday /);
  assert.doesNotMatch(formatWhen(secs(new Date(2026, 11, 20, 8, 0)), now), /Today|Tomorrow/);
});

test("times use the 24-hour clock like the schedule", () => {
  assert.equal(formatWhen(secs(new Date(2026, 11, 14, 15, 5)), now), "Today 15:05");
  assert.equal(formatWhen(secs(new Date(2026, 11, 15, 8, 0)), now), "Tomorrow 08:00");
  assert.match(formatWhen(secs(new Date(2026, 11, 20, 0, 30)), now), / 00:30$/);
});

test("other years show the year", () => {
  assert.match(formatWhen(secs(new Date(2027, 0, 4, 8, 0)), now), /2027/);
  assert.doesNotMatch(formatWhen(secs(new Date(2026, 11, 20, 8, 0)), now), /2026/);
});

test("next run text covers paused and finished routines", () => {
  assert.equal(nextRunText({ paused: true, next_run_at: secs(now) }, now), "Paused");
  assert.equal(nextRunText({ paused: false, next_run_at: null }, now), "No more runs");
  const next = nextRunText({ paused: false, next_run_at: secs(new Date(2026, 11, 15, 8)) }, now);
  assert.match(next, /^Next run Tomorrow /);
});

test("last run text joins the known parts", () => {
  assert.equal(lastRunText(null, now), null);
  const run = {
    label: "Skipped",
    provider: null,
    started_at: secs(new Date(2026, 11, 14, 8, 0)),
    detail: "Every provider hit its usage limit",
    scheduled: true,
  };
  assert.match(lastRunText(run, now), /^Skipped · Today .* · Every provider hit its usage limit$/);
  const manual = { ...run, label: "Done", provider: "Claude", detail: "", scheduled: false };
  assert.match(lastRunText(manual, now), /^Done · Claude · Today .* · run by hand$/);
});

test("times are those of the computer when its zone is known", () => {
  const at = (iso) => Date.parse(iso) / 1000;
  const noon = new Date("2026-12-14T12:00:00Z");
  assert.equal(formatWhen(at("2026-12-14T23:30:00Z"), noon, { timeZone: "Asia/Tokyo" }), "Tomorrow 08:30");
  assert.equal(formatWhen(at("2026-12-14T23:30:00Z"), noon, { timeZone: "America/New_York" }), "Today 18:30");
  const unknown = formatWhen(at("2026-12-14T12:30:00Z"), noon, { timeZone: "Not/AZone" });
  assert.equal(unknown, formatWhen(at("2026-12-14T12:30:00Z"), noon));
});

test("the computer's offset helps when its zone is missing or unknown", () => {
  const at = (iso) => Date.parse(iso) / 1000;
  const noon = new Date("2026-12-14T12:00:00Z");
  for (const timeZone of [undefined, "Not/AZone"]) {
    const computer = { timeZone, offsetSecs: 9 * 3600 };
    assert.equal(formatWhen(at("2026-12-14T23:30:00Z"), noon, computer), "Tomorrow 08:30");
    assert.match(formatWhen(at("2026-12-20T23:30:00Z"), noon, computer), /21.* 08:30$/);
  }
  assert.equal(formatWhen(at("2026-12-14T02:00:00Z"), noon, { offsetSecs: -3 * 3600 }), "Yesterday 23:00");
});

test("a routine offers what fits its state", () => {
  const idle = { paused: false, last_run: { result: "done" } };
  assert.deepEqual(routineActions(idle, true), ["run", "pause", "edit", "delete"]);
  const running = { paused: false, last_run: { result: "running" } };
  assert.deepEqual(routineActions(running, true), ["stop", "pause", "edit", "delete"]);
  assert.deepEqual(routineActions({ paused: true, last_run: null }, true), ["run", "resume", "edit", "delete"]);
});

test("without remote approvals only pause, stop, and delete are offered", () => {
  const running = { paused: false, last_run: { result: "running" } };
  assert.deepEqual(routineActions(running, false), ["stop", "pause", "delete"]);
  assert.deepEqual(routineActions({ paused: true, last_run: null }, false), ["delete"]);
});
