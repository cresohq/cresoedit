import assert from "node:assert/strict";
import { test } from "node:test";

import { formatWhen, lastRunText, nextRunText } from "../web/routines.js";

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
