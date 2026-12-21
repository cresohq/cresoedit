import assert from "node:assert/strict";
import { test } from "node:test";

import {
  BUSY_HINT,
  HISTORY_HINT,
  accountLabel,
  accountRows,
  hasAccountChoice,
  providerHint,
  providerRows,
  switchOptions,
} from "../web/chat_switch.js";

const options = {
  accounts: [
    { id: "work", label: "Work", current: true },
    { id: "home", label: "Home", current: false },
  ],
  api_key: { uses_api_key: false, key_available: false, key_label: "API key (none stored)" },
  providers: [{ provider: "codex", label: "Codex" }],
  can_switch: true,
};

function detail(overrides = {}, summary = {}) {
  return {
    summary: { provider_label: "Claude Code", profile_label: "Work", archived: false, ...summary },
    switch: options,
    ...overrides,
  };
}

test("archived chats and older hosts show no controls", () => {
  assert.equal(switchOptions(detail({}, { archived: true })), null);
  assert.equal(switchOptions(detail({ switch: undefined })), null);
  assert.equal(switchOptions(detail()), options);
});

test("the account control names the current account and the API key", () => {
  assert.equal(accountLabel(detail()), "Work");
  const onKey = { ...options, api_key: { ...options.api_key, uses_api_key: true } };
  assert.equal(accountLabel(detail({ switch: onKey })), "Work · API key");
  assert.equal(accountLabel(detail({ switch: undefined }, { profile_label: "Default" })), "Default");
});

test("account rows mark the current account and only send changes", () => {
  const rows = accountRows(options);
  assert.deepEqual(
    rows.map((row) => [row.label, row.current, row.disabled, row.body]),
    [
      ["Work", true, false, null],
      ["Home", false, false, { profile_id: "home" }],
      ["Account sign-in", true, false, null],
      ["API key (none stored)", false, true, { use_api_key: true }],
    ],
  );
  const onKey = accountRows({ ...options, api_key: { ...options.api_key, uses_api_key: true } });
  assert.deepEqual(onKey.at(-2).body, { use_api_key: false });
  assert.equal(onKey.at(-1).disabled, false);
});

test("a provider without accounts or key choice opens no account list", () => {
  assert.equal(hasAccountChoice({ accounts: [], providers: [] }), false);
  assert.equal(hasAccountChoice(options), true);
  assert.deepEqual(accountRows(null), []);
});

test("provider rows and hint follow the desktop menu", () => {
  assert.deepEqual(providerRows(options), [{ label: "Codex", provider: "codex" }]);
  assert.equal(providerHint(options), HISTORY_HINT);
  assert.equal(providerHint({ ...options, can_switch: false }), BUSY_HINT);
  assert.deepEqual(providerRows(undefined), []);
});
