import assert from "node:assert/strict";
import { test } from "node:test";

import {
  autoScrollAfterScroll,
  distanceFromBottom,
  jumpButtonHidden,
  pinToBottom,
} from "../web/chat_scroll.js";

test("steering while scrolled up follows new messages again and jumps to the bottom", () => {
  const scroll = { chatAutoScroll: false, lastChatScrollTop: 300 };
  const timeline = { scrollTop: 300, scrollHeight: 2000, clientHeight: 600 };
  const jumpButton = { hidden: false };
  pinToBottom(scroll, timeline, jumpButton);
  assert.equal(scroll.chatAutoScroll, true);
  assert.equal(jumpButton.hidden, true);
  assert.equal(timeline.scrollTop, 2000);
  assert.equal(scroll.lastChatScrollTop, 2000);
});

test("pinning without a timeline or jump button still follows new messages", () => {
  const scroll = { chatAutoScroll: false, lastChatScrollTop: 10 };
  pinToBottom(scroll, null, null);
  assert.equal(scroll.chatAutoScroll, true);
  assert.equal(scroll.lastChatScrollTop, 10);
});

test("scrollTop clamped downward while still at the bottom keeps auto-scroll on", () => {
  // The queue strip below collapsed: the timeline got taller and the browser moved scrollTop
  // from 1400 to 1300, but the timeline still ends at the bottom.
  const metrics = { scrollTop: 1300, scrollHeight: 2000, clientHeight: 700 };
  assert.equal(distanceFromBottom(metrics), 0);
  assert.equal(autoScrollAfterScroll(metrics, 1400, true), true);
  assert.equal(jumpButtonHidden(metrics), true);
});

test("a rebuilt timeline that snapped back to the bottom keeps auto-scroll on", () => {
  const metrics = { scrollTop: 1390, scrollHeight: 2000, clientHeight: 600 };
  assert.equal(autoScrollAfterScroll(metrics, 1600, true), true);
});

test("scrolling up away from the bottom pauses auto-scroll and shows the jump button", () => {
  const metrics = { scrollTop: 900, scrollHeight: 2000, clientHeight: 600 };
  assert.equal(autoScrollAfterScroll(metrics, 1400, true), false);
  assert.equal(jumpButtonHidden(metrics), false);
});

test("small jitter or scrolling down above the bottom keeps the current mode", () => {
  const metrics = { scrollTop: 1000, scrollHeight: 2000, clientHeight: 600 };
  assert.equal(autoScrollAfterScroll(metrics, 1001, false), false);
  assert.equal(autoScrollAfterScroll(metrics, 1001, true), true);
  assert.equal(autoScrollAfterScroll(metrics, 800, false), false);
});

test("scrolling back down to the bottom follows new messages again", () => {
  const metrics = { scrollTop: 1385, scrollHeight: 2000, clientHeight: 600 };
  assert.equal(autoScrollAfterScroll(metrics, 1200, false), true);
});
