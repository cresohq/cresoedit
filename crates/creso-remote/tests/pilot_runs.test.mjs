import assert from "node:assert/strict";
import { test } from "node:test";

import { pilotRuns, runChips, stopIssueAction } from "../web/pilot_runs.js";

const run = (number, slot, extra = {}) => ({ number, slot, phase: "Agent working", ...extra });

test("lists every run, else the single current issue of older desktops", () => {
  assert.deepEqual(pilotRuns({ runs: [run(1, 1), run(2, 2)], current: run(1, 1) }).map((r) => r.number), [1, 2]);
  assert.deepEqual(pilotRuns({ current: run(7, 0) }).map((r) => r.number), [7]);
  assert.deepEqual(pilotRuns({ runs: [], current: null }), []);
  assert.deepEqual(pilotRuns(null), []);
});

test("shows the slot only while several issues run", () => {
  assert.deepEqual(runChips(run(1, 2, { provider: "Codex" }), 2), ["Agent working", "Slot 2", "Codex"]);
  assert.deepEqual(runChips(run(1, 1), 1), ["Agent working"]);
  assert.deepEqual(runChips(run(1, 0), 3), ["Agent working"]);
});

test("stopping one issue sends its number", () => {
  assert.deepEqual(stopIssueAction(12), { stop_issue: { issue: 12 } });
});
