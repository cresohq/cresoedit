import assert from "node:assert/strict";
import { test } from "node:test";

import { defaultPlanTime, resolvePlanSendAt } from "../web/schedule.js";

const secs = (date) => Math.floor(date.getTime() / 1000);

test("default time is one minute ahead and wraps past midnight", () => {
  assert.equal(defaultPlanTime(new Date(2026, 11, 11, 9, 5, 30)), "09:06");
  assert.equal(defaultPlanTime(new Date(2026, 11, 11, 23, 59, 10)), "00:00");
});

test("a time still ahead today plans for today, otherwise for tomorrow", () => {
  const now = new Date(2026, 11, 11, 18, 30, 15);
  assert.equal(resolvePlanSendAt("18:45", now), secs(new Date(2026, 11, 11, 18, 45)));
  assert.equal(resolvePlanSendAt("9:00", now), secs(new Date(2026, 11, 12, 9, 0)));
  // The current minute has already started, so it means tomorrow, like the desktop.
  assert.equal(resolvePlanSendAt("18:30", now), secs(new Date(2026, 11, 12, 18, 30)));
});

test("invalid times are rejected", () => {
  const now = new Date(2026, 11, 11, 18, 30);
  for (const value of ["", "24:00", "12:60", "noon", "1230", null, undefined]) {
    assert.equal(resolvePlanSendAt(value, now), null, String(value));
  }
});
