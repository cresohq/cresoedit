import assert from "node:assert/strict";
import { test } from "node:test";

import { headerLabel, wakeupLabel } from "../web/background.js";

test("header names the task count, or the wake-up when no task runs", () => {
  assert.equal(headerLabel(0), "Waiting for wake-up");
  assert.equal(headerLabel(2), "Running in background (2)");
});

test("wake-up shows an absolute time and the reason like the desktop", () => {
  const atSecs = Math.floor(new Date(2026, 11, 8, 21, 36).getTime() / 1000);
  assert.equal(wakeupLabel({ at_secs: atSecs, reason: " check CI " }), "Wakes up at 21:36 · check CI");
  assert.equal(wakeupLabel({ at_secs: atSecs, reason: "" }), "Wakes up at 21:36");
  assert.equal(wakeupLabel({ at_secs: "x", reason: "" }), "Wakes up soon");
});
