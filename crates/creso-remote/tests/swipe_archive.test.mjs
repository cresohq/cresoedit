import assert from "node:assert/strict";
import { test } from "node:test";

import {
  ACTION_WIDTH,
  archiveNeedsConfirm,
  commits,
  deferWhileSwiping,
  gestureKind,
  revealFor,
  settle,
} from "../web/swipe_archive.js";

const WIDTH = 360;

test("without a mark button only a mostly horizontal move to the left starts a swipe", () => {
  assert.equal(gestureKind(-4, 2, false), null, "too short to tell");
  assert.equal(gestureKind(-20, 5, false), "swipe");
  assert.equal(gestureKind(-20, 30, false), "scroll");
  assert.equal(gestureKind(20, 5, false), "scroll", "nothing to reveal on the left");
  assert.equal(gestureKind(20, 5, true), "swipe", "an open row can be closed");
});

test("the card follows the finger within its width", () => {
  assert.equal(revealFor(0, -50, WIDTH), 50);
  assert.equal(revealFor(ACTION_WIDTH, 200, WIDTH), 0);
  assert.equal(revealFor(ACTION_WIDTH, -900, WIDTH), WIDTH);
});

test("letting go closes, opens, or archives depending on the distance", () => {
  assert.equal(settle(20, WIDTH, 0), "closed");
  assert.equal(settle(60, WIDTH, 0), "open");
  assert.equal(settle(220, WIDTH, 0), "commit");
  assert.equal(commits(80, 100), false, "a narrow card still shows the button first");
});

test("a flick decides by its direction and never archives a short swipe", () => {
  assert.equal(settle(20, WIDTH, -1), "open");
  assert.equal(settle(220, WIDTH, 1), "closed");
});

test("a row with a mark button can be swiped to the right as well", () => {
  assert.equal(gestureKind(20, 5, false, true), "swipe");
  assert.equal(gestureKind(20, 30, false, true), "scroll");
  assert.equal(revealFor(0, 50, WIDTH, true), -50);
  assert.equal(revealFor(0, 900, WIDTH, true), -WIDTH);
  assert.equal(revealFor(0, 50, WIDTH), 0, "nothing to reveal without the button");
});

test("swiping an open row back stops at closed on both sides", () => {
  assert.equal(revealFor(ACTION_WIDTH, 200, WIDTH, true), 0);
  assert.equal(revealFor(-ACTION_WIDTH, -200, WIDTH, true), 0);
  assert.equal(revealFor(-ACTION_WIDTH, 900, WIDTH, true), -WIDTH);
});

test("letting go on the mark side mirrors the archive side", () => {
  assert.equal(settle(-20, WIDTH, 0), "closed");
  assert.equal(settle(-60, WIDTH, 0), "open");
  assert.equal(settle(-220, WIDTH, 0), "commit");
  assert.equal(settle(-20, WIDTH, 1), "open");
  assert.equal(settle(-220, WIDTH, -1), "closed");
  assert.equal(settle(0, WIDTH, 1), "closed");
});

test("chats with running or waiting work ask first", () => {
  const idle = { run_state: "idle", has_pending_permission: false, has_pending_plan: false };
  assert.equal(archiveNeedsConfirm(idle), false);
  assert.equal(archiveNeedsConfirm({ ...idle, run_state: "error" }), false);
  assert.equal(archiveNeedsConfirm({ ...idle, run_state: "working" }), true);
  assert.equal(archiveNeedsConfirm({ ...idle, has_pending_plan: true }), true);
  assert.equal(archiveNeedsConfirm({ ...idle, background_task_count: 1 }), true);
  assert.equal(archiveNeedsConfirm({ ...idle, background_wakeup: { at_secs: 1 } }), true);
  assert.equal(archiveNeedsConfirm({ ...idle, usage_limit_continue_at_secs: 1 }), true);
});

test("renders are not held back without a gesture", () => {
  assert.equal(deferWhileSwiping(() => assert.fail("must not be stored")), false);
});
