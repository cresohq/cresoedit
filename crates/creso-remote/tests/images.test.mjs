import assert from "node:assert/strict";
import { test } from "node:test";

import {
  IMAGE_LIMITS,
  UNSUPPORTED_MESSAGE,
  addImagesError,
  base64Bytes,
  chipThumbnails,
  imagesPayload,
  mergeRestoredImages,
  needsReencode,
  offersCamera,
  parseDataUrl,
  pendingImages,
  scaledSize,
  sendBlockedReason,
  setPendingImages,
} from "../web/images.js";

const image = (bytes) => ({ mimeType: "image/jpeg", data: "A".repeat(Math.ceil(bytes / 3) * 4) });

test("parses Base64 data URLs and measures their bytes", () => {
  assert.deepEqual(parseDataUrl("data:image/png;base64,iVBO"), { mimeType: "image/png", data: "iVBO" });
  assert.equal(parseDataUrl("data:text/plain;base64,aGk="), null);
  assert.equal(parseDataUrl(null), null);
  assert.equal(base64Bytes("aGk="), 2);
  assert.equal(base64Bytes("aA=="), 1);
  assert.equal(base64Bytes("AAAA"), 3);
});

test("scales large photos to the longest edge and keeps small ones", () => {
  assert.deepEqual(scaledSize(4032, 3024), { width: 2048, height: 1536 });
  assert.deepEqual(scaledSize(1170, 2532), { width: 946, height: 2048 });
  assert.deepEqual(scaledSize(800, 600), { width: 800, height: 600 });
});

test("re-encodes large, huge, or unusual formats only", () => {
  const small = { type: "image/jpeg", size: 500_000, width: 1200, height: 900 };
  assert.equal(needsReencode(small), false);
  assert.equal(needsReencode({ ...small, type: "image/png" }), false);
  assert.equal(needsReencode({ ...small, type: "image/heic" }), true);
  assert.equal(needsReencode({ ...small, size: 5_000_000 }), true);
  assert.equal(needsReencode({ ...small, width: 4032 }), true);
});

test("caps the image count and sizes like the host", () => {
  assert.equal(addImagesError([], [image(1000)]), null);
  const six = Array.from({ length: IMAGE_LIMITS.maxImages }, () => image(10));
  assert.match(addImagesError(six, [image(10)]), /at most 6/);
  assert.match(addImagesError([], [image(IMAGE_LIMITS.maxBytes + 3)]), /12 MiB/);
  const big = image(10 * 1024 * 1024);
  assert.equal(addImagesError([big], [big]), null);
  assert.match(addImagesError([big, big], [big]), /too large together/);
});

test("keeps pending images per chat until they are cleared", () => {
  const first = image(10);
  setPendingImages("chat-a", [first]);
  assert.deepEqual(pendingImages("chat-a"), [first]);
  assert.deepEqual(pendingImages("chat-b"), []);
  setPendingImages("chat-a", []);
  assert.deepEqual(pendingImages("chat-a"), []);
});

test("sends image-only prompts now but never plans or sends unsupported images", () => {
  assert.equal(sendBlockedReason(false, null, 1, true), null);
  assert.equal(sendBlockedReason(false, null, 0, false), null);
  assert.equal(sendBlockedReason(false, null, 2, false), UNSUPPORTED_MESSAGE);
  assert.match(sendBlockedReason(true, 1_000, 1, true), /planned for later/);
  assert.match(sendBlockedReason(true, null, 0, true), /Pick a time/);
  assert.deepEqual(imagesPayload([{ mimeType: "image/png", data: "iVBO", previewUrl: "x" }]), [
    { mime_type: "image/png", data: "iVBO" },
  ]);
});

test("timeline thumbnails come from image chips only", () => {
  const chips = [
    { label: "main.rs:1-3", path: "main.rs" },
    { label: "Image 1", image: { mime_type: "image/png", data: "iVBO" } },
    { label: "Broken", image: { mime_type: "text/plain", data: "aGk=" } },
  ];
  assert.deepEqual(chipThumbnails(chips), [{ label: "Image 1", src: "data:image/png;base64,iVBO" }]);
  assert.deepEqual(chipThumbnails(undefined), []);
});

test("a failed send restores its images before ones added meanwhile, up to the cap", () => {
  const sent = [image(1), image(2)];
  const added = image(3);
  assert.deepEqual(mergeRestoredImages(sent, [added]), [...sent, added]);
  assert.deepEqual(mergeRestoredImages(sent, [sent[0], added]), [...sent, added]);
  const many = Array.from({ length: 6 }, () => image(4));
  assert.equal(mergeRestoredImages(sent, many).length, IMAGE_LIMITS.maxImages);
  assert.deepEqual(mergeRestoredImages(sent, many).slice(0, 2), sent);
});

test("only touch devices choose between camera and library", () => {
  const media = (coarse) => (query) => ({ matches: query === "(pointer: coarse)" && coarse });
  assert.equal(offersCamera(media(true)), true);
  assert.equal(offersCamera(media(false)), false);
  assert.equal(offersCamera(null), false);
});
