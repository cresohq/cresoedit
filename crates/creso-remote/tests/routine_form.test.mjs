import assert from "node:assert/strict";
import { test } from "node:test";

import {
  buildSchedule,
  formValues,
  isChanged,
  otherTimeZone,
  parseDate,
  pickProvider,
  pickQuick,
  quickLabel,
  quickSchedule,
  routineFields,
  toggleWeekday,
  weekdayOf,
} from "../web/routine_form.js";

/** What the computer answers for a new routine on Monday, January 4th. */
const NEW = {
  id: null,
  version: null,
  name: "",
  prompt: "",
  schedule: quickSchedule("daily", "2027-01-04", "09:00"),
  provider: "claude",
  profile_id: null,
  model: null,
  thinking: null,
  folder: "project",
  catch_up: true,
  today: "2027-01-04",
};
const filled = (change = {}) => ({ ...formValues(NEW), name: "Triage", prompt: "Look at issues", ...change });

test("the form sends what the computer answered when nothing changed", () => {
  const schedules = [
    quickSchedule("daily", "2027-01-04", "09:00"),
    quickSchedule("weekdays", "2027-01-04", "09:00"),
    quickSchedule("weekly", "2027-01-04", "09:00"),
    quickSchedule("monthly", "2027-01-31", "09:00"),
    { repeat: "custom", every: 3, unit: "weeks", weekdays: ["mon", "sun"], time: "23:59", start: "2026-12-01", ends: { on: "2027-02-01" } },
    { repeat: "custom", every: 2, unit: "months", month_day: 31, time: "00:00", start: "2026-12-01", ends: { after_runs: 4 } },
    { repeat: "custom", every: 1, unit: "years", time: "08:00", start: "2026-12-01", ends: "never" },
  ];
  for (const schedule of schedules) {
    const dto = {
      ...NEW,
      name: "Triage",
      prompt: "Look\nat issues",
      schedule,
      profile_id: "work",
      model: "opus",
      thinking: { option: "effort", value: "high" },
      folder: "worktree",
      catch_up: false,
    };
    const { fields } = routineFields(formValues(dto));
    const { id, version, today, ...sent } = dto;
    assert.deepEqual(fields, sent);
  }
});

test("quick choices start today", () => {
  const weekly = pickQuick(filled(), "weekly");
  assert.deepEqual(buildSchedule(weekly).schedule.weekdays, ["mon"]);
  assert.equal(buildSchedule(weekly).schedule.start, "2027-01-04");
  assert.equal(buildSchedule(pickQuick(filled(), "monthly")).schedule.month_day, 4);
  assert.equal(buildSchedule(pickQuick(filled(), "weekdays")).schedule.weekdays.length, 5);
});

test("picking the current choice again keeps its schedule", () => {
  const friday = { ...quickSchedule("weekly", "2026-12-04", "07:00") };
  const values = formValues({ ...NEW, schedule: friday });
  assert.equal(pickQuick(values, "weekly"), values);
  assert.equal(quickLabel(values, "weekly"), "Weekly on Friday");
  assert.equal(quickLabel(values, "monthly"), "Monthly on the 4th");
});

test("Custom starts from the schedule shown so far", () => {
  const values = pickQuick(pickQuick(filled(), "monthly"), "custom");
  assert.equal(values.unit, "months");
  assert.equal(values.monthDay, "4");
  const { schedule } = buildSchedule(values);
  assert.deepEqual([schedule.repeat, schedule.every, schedule.ends], ["custom", 1, "never"]);
});

test("the typed time applies to every choice", () => {
  assert.equal(buildSchedule(filled({ time: "18:45" })).schedule.time, "18:45");
  assert.equal(buildSchedule(pickQuick(filled({ time: "18:45" }), "weekly")).schedule.time, "18:45");
  assert.equal(buildSchedule(filled({ time: "18:45:00" })).schedule.time, "18:45");
});

test("invalid input is explained", () => {
  const custom = (change) => ({ ...pickQuick(filled(), "custom"), ...change });
  const cases = [
    [filled({ name: "  " }), /name/],
    [filled({ prompt: "\n" }), /prompt/],
    [filled({ time: "" }), /time/],
    [filled({ time: "24:00" }), /time/],
    [custom({ every: "0" }), /1 to 999 days/],
    [custom({ every: "1000" }), /1 to 999/],
    [custom({ every: "2.5" }), /1 to 999/],
    [custom({ unit: "months", monthDay: "32" }), /1 to 31/],
    [custom({ start: "" }), /start date/],
    [custom({ ends: "on", endDate: "" }), /end date/],
    [custom({ ends: "on", endDate: "2027-01-03" }), /before the start/],
    [custom({ ends: "after", endRuns: "0" }), /at least one run/],
  ];
  for (const [values, message] of cases) assert.match(routineFields(values).error ?? "", message);
});

test("weekdays keep their order and only apply to weeks", () => {
  let values = { ...pickQuick(filled(), "custom"), unit: "weeks" };
  values = toggleWeekday(toggleWeekday(values, "sun"), "wed");
  assert.deepEqual(buildSchedule(values).schedule.weekdays, ["mon", "wed", "sun"]);
  assert.deepEqual(toggleWeekday(values, "mon").weekdays, ["wed", "sun"]);
  assert.equal("weekdays" in buildSchedule({ ...values, unit: "days" }).schedule, false);
});

test("another agent starts with its own defaults", () => {
  const values = filled({ profileId: "work", model: "opus", thinking: { option: "effort", value: "high" } });
  const other = pickProvider(values, "codex");
  assert.deepEqual([other.profileId, other.model, other.thinking], [null, null, null]);
  assert.equal(pickProvider(values, "claude"), values);
});

test("only real changes ask before closing", () => {
  const start = formValues(NEW);
  assert.equal(isChanged(start, { ...start }), false);
  assert.equal(isChanged(start, { ...start, prompt: "x" }), true);
});

test("dates are checked and know their weekday", () => {
  assert.equal(parseDate("2027-02-29"), null);
  assert.equal(parseDate("soon"), null);
  assert.deepEqual(parseDate("2028-02-29"), { year: 2028, month: 2, day: 29 });
  assert.equal(weekdayOf("2027-01-04"), "mon");
  assert.equal(weekdayOf("2027-01-10"), "sun");
});

test("the computer's time zone is named only when it differs", () => {
  const phone = ["Europe/Berlin", 3600];
  assert.equal(otherTimeZone("Europe/Berlin", 3600, ...phone), null);
  assert.equal(otherTimeZone("Europe/Paris", 3600, ...phone), null, "the same clock");
  assert.equal(otherTimeZone("Africa/Algiers", 3600, ...phone), "Africa/Algiers", "another summer");
  assert.equal(otherTimeZone("America/New_York", -18000, ...phone), "America/New_York");
  assert.equal(otherTimeZone(null, 3600, ...phone), null);
  assert.equal(otherTimeZone(null, -12600, ...phone), "UTC-3:30");
  assert.equal(otherTimeZone(null, 0, ...phone), "UTC");
  assert.equal(otherTimeZone(null, null, ...phone), null);
  assert.equal(otherTimeZone("Not/AZone", 0, ...phone), "Not/AZone");
});
