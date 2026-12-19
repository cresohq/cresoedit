import assert from "node:assert/strict";
import { test } from "node:test";

import { isPermissionOption, reportsOptions } from "../web/chat_choice.js";

const permission = { id: "creso_permission", current_value: "ask", choices: [] };
const effort = { id: "effort", category: "thought_level", current_value: "high", choices: [] };
const model = { id: "model", category: "model", current_value: "opus", choices: [] };

test("recognizes the host's permission control", () => {
  assert.equal(isPermissionOption(permission), true);
  assert.equal(isPermissionOption({ id: "mode", category: "mode" }), false);
});

test("a chat with only thinking levels and the permission control reported nothing", () => {
  assert.equal(reportsOptions([permission, effort], []), false);
  assert.equal(reportsOptions([permission], undefined), false);
  assert.equal(reportsOptions([permission, model], []), true);
  assert.equal(reportsOptions([permission], [{ id: "opus" }]), true);
});
