import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";

import { defaultPlanTime, resolvePlanSendAt } from "../web/schedule.js";

const secs = (date) => Math.floor(date.getTime() / 1000);
const scheduleUrl = new URL("../web/schedule.js", import.meta.url).href;

function runInTz(tz, script) {
  const out = execFileSync(process.execPath, ["--input-type=module", "-e", script], {
    env: { ...process.env, TZ: tz },
    encoding: "utf8",
  });
  return JSON.parse(out.trim());
}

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

test("autumn clock fallback keeps the one-minute delay inside the repeated hour", () => {
  const result = runInTz(
    "Europe/Berlin",
    `
    import { defaultPlanTime, resolvePlanSendAt } from ${JSON.stringify(scheduleUrl)};
    const second0210 = new Date("2026-10-25T02:10:00+01:00");
    const first0210 = new Date("2026-10-25T02:10:00+02:00");
    const beforeFallback = new Date("2026-10-25T02:59:00+02:00");
    console.log(JSON.stringify({
      secondDefault: defaultPlanTime(second0210),
      secondDelayMins: (resolvePlanSendAt(defaultPlanTime(second0210), second0210) * 1000 - second0210.getTime()) / 60000,
      firstDelayMins: (resolvePlanSendAt(defaultPlanTime(first0210), first0210) * 1000 - first0210.getTime()) / 60000,
      acrossFallbackDelayMins: (resolvePlanSendAt(defaultPlanTime(beforeFallback), beforeFallback) * 1000 - beforeFallback.getTime()) / 60000,
    }));
    `,
  );
  assert.equal(result.secondDefault, "02:11");
  assert.equal(result.secondDelayMins, 1);
  assert.equal(result.firstDelayMins, 1);
  assert.equal(result.acrossFallbackDelayMins, 1);
});

test("spring clock jump schedules tomorrow at the requested local time", () => {
  const result = runInTz(
    "Europe/Berlin",
    `
    import { defaultPlanTime, resolvePlanSendAt } from ${JSON.stringify(scheduleUrl)};
    const noonSpring = new Date("2026-03-29T12:00:00+02:00");
    const beforeJump = new Date("2026-03-29T01:59:00+01:00");
    const next0230 = resolvePlanSendAt("02:30", noonSpring);
    const expectedTomorrow0230 = Math.floor(new Date("2026-03-30T02:30:00+02:00").getTime() / 1000);
    const beforeJumpDelayMins = (resolvePlanSendAt(defaultPlanTime(beforeJump), beforeJump) * 1000 - beforeJump.getTime()) / 60000;
    console.log(JSON.stringify({ next0230, expectedTomorrow0230, beforeJumpDelayMins }));
    `,
  );
  assert.equal(result.next0230, result.expectedTomorrow0230);
  assert.equal(result.beforeJumpDelayMins, 1);
});
