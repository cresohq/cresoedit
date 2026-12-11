import assert from "node:assert/strict";
import { test } from "node:test";

import { runRestore } from "../web/restore.js";

test("a failed restore shows the error and enables the button again", async () => {
  const button = { disabled: false };
  const errors = [];
  const ok = await runRestore(
    button,
    async () => {
      assert.equal(button.disabled, true, "disabled while the request runs");
      throw new Error("Agent CLI is not available");
    },
    (message) => errors.push(message),
  );
  assert.equal(ok, false);
  assert.equal(button.disabled, false);
  assert.deepEqual(errors, ["Agent CLI is not available"]);
});

test("a successful restore keeps the button disabled and shows no error", async () => {
  const button = { disabled: false };
  const errors = [];
  const ok = await runRestore(button, async () => ({}), (message) => errors.push(message));
  assert.equal(ok, true);
  assert.equal(button.disabled, true);
  assert.deepEqual(errors, []);
});

test("repeated taps while the request runs send one restore", async () => {
  const button = { disabled: false };
  let calls = 0;
  let finish;
  const pending = new Promise((resolve) => {
    finish = resolve;
  });
  const restore = () => {
    calls += 1;
    return pending;
  };
  const first = runRestore(button, restore, () => {});
  const second = await runRestore(button, restore, () => {});
  finish();
  assert.equal(await first, true);
  assert.equal(second, false);
  assert.equal(calls, 1);
});
