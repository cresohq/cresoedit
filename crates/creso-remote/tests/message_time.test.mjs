import assert from "node:assert/strict";
import { test } from "node:test";

import { formatMessageTime, messageTimesEnabled } from "../web/message_time.js";

const secs = (date) => Math.floor(date.getTime() / 1000);
const now = new Date(2026, 11, 19, 15, 0);

test("shows only the time for today", () => {
  assert.equal(formatMessageTime(secs(new Date(2026, 11, 19, 9, 5)), now, "de-DE"), "09:05");
});

test("names yesterday and dates older messages", () => {
  assert.equal(
    formatMessageTime(secs(new Date(2026, 11, 18, 14, 32)), now, "de-DE"),
    "Yesterday 14:32",
  );
  const older = formatMessageTime(secs(new Date(2026, 11, 3, 14, 32)), now, "en-GB");
  assert.equal(older, "3 Dec 14:32");
  const lastYear = formatMessageTime(secs(new Date(2025, 11, 3, 14, 32)), now, "en-GB");
  assert.equal(lastYear, "3 Dec 2025 14:32");
});

test("messages without a time get no label", () => {
  assert.equal(formatMessageTime(undefined, now), "");
  assert.equal(formatMessageTime(null, now), "");
  assert.equal(formatMessageTime(0, now), "");
});

test("the switch is on unless turned off", () => {
  assert.equal(messageTimesEnabled(null), true);
  assert.equal(messageTimesEnabled("1"), true);
  assert.equal(messageTimesEnabled("0"), false);
});
