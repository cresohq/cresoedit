import assert from "node:assert/strict";
import { test } from "node:test";

import { messageAuthor } from "../web/message_author.js";

test("labels each reply with the provider that wrote it", () => {
  assert.equal(messageAuthor({ role: "Assistant", provider: "codex" }, "Claude Code"), "Codex");
  assert.equal(messageAuthor({ role: "Assistant", provider: "claude" }, "Codex"), "Claude Code");
});

test("falls back to the chat's provider for replies without one", () => {
  assert.equal(messageAuthor({ role: "Assistant" }, "Codex"), "Codex");
  assert.equal(messageAuthor({ role: "Assistant", provider: "future" }, "Codex"), "Codex");
  assert.equal(messageAuthor({ role: "Assistant", provider: "toString" }, "Codex"), "Codex");
  assert.equal(messageAuthor({ role: "Assistant" }, ""), "Assistant");
});

test("labels prompts as the user", () => {
  assert.equal(messageAuthor({ role: "User", provider: "codex" }, "Codex"), "You");
});
