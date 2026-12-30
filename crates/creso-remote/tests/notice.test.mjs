import assert from "node:assert/strict";
import { test } from "node:test";

import { noticeState, replacementLinks } from "../web/notice.js";

test("the likely replacement comes first and all three links are always available", () => {
  const ios = "https://edit.creso.dev/phone/#iphone";
  const android = "https://edit.creso.dev/phone/#android";
  const desktop = "https://edit.creso.dev/download/";
  for (const [userAgent, maxTouchPoints, first] of [
    ["Mozilla/5.0 (iPhone; CPU iPhone OS)", 5, ios],
    ["Mozilla/5.0 (iPad; CPU OS)", 0, ios],
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X)", 5, ios],
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X)", 0, desktop],
    ["Mozilla/5.0 (Linux; Android 14)", 5, android],
    ["Unknown", 0, desktop],
  ]) {
    const urls = replacementLinks({ userAgent, maxTouchPoints }).map(([, url]) => url);
    assert.equal(urls[0], first, userAgent);
    assert.deepEqual(urls.sort(), [ios, android, desktop].sort(), userAgent);
  }
});

function installStorage(t, get) {
  const original = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  Object.defineProperty(globalThis, "localStorage", { configurable: true, get });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "localStorage", original);
    else delete globalThis.localStorage;
  });
}

test("closing the notice survives a reload", (t) => {
  const values = new Map();
  installStorage(t, () => ({
    getItem: (key) => values.get(key),
    setItem: (key, value) => values.set(key, value),
  }));
  const notice = noticeState();
  assert.equal(notice.closed, false);
  notice.close();
  assert.equal(notice.closed, true);
  assert.equal(noticeState().closed, true);
});

test("when storage is blocked the notice still closes for this visit", (t) => {
  installStorage(t, () => { throw new Error("storage blocked"); });
  const notice = noticeState();
  assert.equal(notice.closed, false);
  notice.close();
  assert.equal(notice.closed, true);
  assert.equal(noticeState().closed, false);
});
