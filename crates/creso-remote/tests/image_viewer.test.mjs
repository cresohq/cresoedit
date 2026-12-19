import assert from "node:assert/strict";
import { test } from "node:test";

import { clampOffset, counterLabel, pinchTransform, stepIndex, swipeStep, ZOOM } from "../web/image_viewer.js";
import { chipThumbnails, thumbnailIndex } from "../web/images.js";

const thumb = (index) => ({ classList: { contains: (name) => name === "msg-image" }, dataset: { index: String(index) } });

test("the viewer shows the message's image thumbnails, starting at the tapped one", () => {
  const images = chipThumbnails([
    { label: "notes.md", path: "notes.md" },
    { label: "a.png", image: { mime_type: "image/png", data: "AAAA" } },
    { label: "b.jpg", image: { mime_type: "image/jpeg", data: "BBBB" } },
  ]);
  assert.deepEqual(images.map((image) => image.label), ["a.png", "b.jpg"]);
  assert.equal(thumbnailIndex(thumb(1), images.length), 1);
  assert.equal(thumbnailIndex(thumb(0), images.length), 0);
});

test("taps outside a thumbnail or with a stale index open nothing", () => {
  assert.equal(thumbnailIndex(null, 2), null);
  assert.equal(thumbnailIndex({ classList: { contains: () => false }, dataset: { index: "0" } }, 2), null);
  assert.equal(thumbnailIndex(thumb(2), 2), null);
  assert.equal(thumbnailIndex(thumb(-1), 2), null);
  assert.equal(thumbnailIndex({ ...thumb(0), dataset: {} }, 2), null);
});

test("next and previous stay within the message's images", () => {
  assert.equal(stepIndex(0, 1, 3), 1);
  assert.equal(stepIndex(2, 1, 3), 2);
  assert.equal(stepIndex(0, -1, 3), 0);
  assert.equal(stepIndex(5, 0, 3), 2);
  assert.equal(stepIndex(0, 1, 0), 0);
});

test("the counter appears only with several images", () => {
  assert.equal(counterLabel(0, 1), "");
  assert.equal(counterLabel(1, 3), "2 / 3");
});

test("a horizontal swipe goes to the next or previous image", () => {
  assert.equal(swipeStep(-80, 10), 1);
  assert.equal(swipeStep(80, -10), -1);
  assert.equal(swipeStep(30, 0), 0, "too short");
  assert.equal(swipeStep(-80, 120), 0, "mostly vertical");
});

test("panning a zoomed image stops at its edges", () => {
  assert.equal(clampOffset(500, 1000, 400), 300);
  assert.equal(clampOffset(-500, 1000, 400), -300);
  assert.equal(clampOffset(120, 1000, 400), 120);
  assert.equal(clampOffset(50, 300, 400), 0, "smaller than the screen stays centered");
});

test("pinching zooms around the fingers within the zoom limits", () => {
  const center = { x: 200, y: 400 };
  const start = { s: 1, x: 0, y: 0, mid: { x: 300, y: 400 }, dist: 100 };
  const zoomed = pinchTransform(start, { mid: { x: 300, y: 400 }, dist: 200 }, center);
  assert.deepEqual(zoomed, { s: 2, x: -100, y: 0 });
  // The image point under the fingers stays under them.
  assert.equal(center.x + zoomed.x + zoomed.s * 100, 300);

  assert.equal(pinchTransform(start, { mid: start.mid, dist: 10_000 }, center).s, ZOOM.max);
  assert.equal(pinchTransform(start, { mid: start.mid, dist: 10 }, center).s, ZOOM.min);
  assert.equal(pinchTransform({ ...start, dist: 0 }, { mid: start.mid, dist: 50 }, center).s, 1);
});
