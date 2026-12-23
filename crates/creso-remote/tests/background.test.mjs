import assert from "node:assert/strict";
import { test } from "node:test";

import { headerLabel, prunePending, runStatus, wakeupKey, wakeupLabel } from "../web/background.js";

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

test("pending stop and cancel requests end when their item is gone", () => {
  const keys = new Set(["chat-1\nt1", "chat-1\nt2", "chat-2\nt1"]);
  prunePending(keys, "chat-1", ["t2"]);
  assert.deepEqual([...keys], ["chat-1\nt2", "chat-2\nt1"]);

  const wakeup = { at_secs: 1000, reason: "" };
  const cancels = new Set([wakeupKey("chat-1", wakeup)]);
  prunePending(cancels, "chat-1", ["1000"]);
  assert.equal(cancels.size, 1);
  // A new wake-up replaces the cancelled one: its Stop button is ready again.
  prunePending(cancels, "chat-1", ["2000"]);
  assert.equal(cancels.size, 0);
});

test("status pill says Background only between turns with work left", () => {
  const label = (summary, needsApproval = false) => runStatus(summary, needsApproval).label;
  assert.equal(label({ run_state: "idle", background_task_count: 0 }), "Idle");
  assert.deepEqual(runStatus({ run_state: "idle", background_task_count: 1 }, false), {
    kind: "background",
    label: "Background",
  });
  assert.equal(label({ run_state: "idle", background_wakeup: { at_secs: 1 } }), "Background");
  assert.equal(label({ run_state: "working", background_task_count: 1 }), "Working");
  assert.equal(label({ run_state: "error", background_task_count: 1 }), "Error");
  assert.equal(label({ run_state: "idle", background_task_count: 1 }, true), "Approval");
  const limited = { run_state: "idle", background_task_count: 1, usage_limit_continue_at_secs: 0 };
  assert.equal(label(limited), "Waiting");
});
