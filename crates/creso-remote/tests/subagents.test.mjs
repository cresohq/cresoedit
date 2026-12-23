import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  groupToolCalls,
  splitToolCalls,
  subagentActivity,
  subagentHeading,
  subagentStatus,
} from "../web/subagents.js";

const call = (id, status = "Completed", extra = {}) => ({ call_id: id, name: "execute", summary: id, status, ...extra });
const launch = (id, status, subagent = {}) => call(id, status, { summary: "Task", subagent: { label: "Explore", ...subagent } });
const child = (id, parent, status = "Completed") => call(id, status, { parent_call_id: parent });

test("calls made inside a subagent nest under their launch", () => {
  const entries = groupToolCalls([
    call("a"),
    launch("s1", "Running"),
    child("c1", "s1"),
    call("b"),
    child("c2", "s1"),
    child("orphan", "elsewhere"),
  ]);
  const shape = entries.map((e) => (e.launch ? `${e.launch.call_id}[${e.children.map((c) => c.call_id)}]` : e.call.call_id));
  assert.deepEqual(shape, ["a", "s1[c1,c2]", "b", "orphan"]);
});

test("status follows the provider's state, else running children", () => {
  assert.equal(subagentStatus(launch("s", "Running", { state: "Completed" }), []), "Completed");
  assert.equal(subagentStatus(launch("s", "Completed", { state: "Stopped" }), []), "Stopped");
  assert.equal(subagentStatus(launch("s", "Completed"), [child("c", "s", "Running")]), "Running");
  assert.equal(subagentStatus(launch("s", "Completed"), [child("c", "s")]), "Completed");
});

test("a delegated task no agent could run shows skipped", () => {
  assert.equal(subagentStatus(launch("s", "Completed", { state: "Skipped" }), []), "Skipped");
});

test("a stopped subagent shows stopped, a failed one failed", () => {
  assert.equal(subagentStatus(launch("s", "Failed", { state: "Stopped" }), []), "Stopped");
  assert.equal(subagentStatus(launch("s", "Failed", { state: "Failed" }), []), "Failed");
  assert.equal(subagentStatus(launch("s", "Failed"), []), "Failed");
});

test("heading names the agent, the task, and the call count like the desktop", () => {
  assert.deepEqual(subagentHeading(launch("s", "Running", { task: "Find the parser" }), [child("c", "s")]), {
    title: "Subagent · Explore",
    detail: "Find the parser · 1 tool call",
  });
  assert.deepEqual(subagentHeading(launch("s", "Running", { label: "" }), []), { title: "Subagent", detail: "" });
});

test("a nested subagent's calls stay in the outer block", () => {
  const inner = { ...launch("s2", "Running"), parent_call_id: "s1" };
  const entries = groupToolCalls([launch("s1", "Running"), inner, child("c", "s2")]);
  assert.equal(entries.length, 1);
  assert.deepEqual(entries[0].children.map((c) => c.call_id), ["s2", "c"]);
});

test("pending launch with calls runs", () => {
  assert.equal(subagentStatus(launch("s", "Pending"), [child("c", "s")]), "Running");
  assert.equal(subagentStatus(launch("s", "Pending"), []), "Pending");
});

test("subagents split off from the plain tool calls", () => {
  const { calls, subagents } = splitToolCalls(
    groupToolCalls([call("a"), launch("s", "Running"), child("c", "s"), call("b"), child("orphan", "elsewhere")]),
  );
  assert.deepEqual(calls.map((c) => c.call_id), ["a", "b", "orphan"]);
  assert.deepEqual(subagents.map((e) => `${e.launch.call_id}[${e.children.map((c) => c.call_id)}]`), ["s[c]"]);
  assert.deepEqual(splitToolCalls(groupToolCalls([call("x")])).subagents, []);
});

test("activity names the subagent's latest call", () => {
  assert.equal(subagentActivity([]), "");
  assert.equal(subagentActivity([child("c1", "s"), { ...child("c2", "s"), name: "Grep", summary: "parser\nmore" }]), "Grep: parser");
  assert.equal(subagentActivity([{ ...child("c", "s"), name: "Read", summary: "Read Cargo.toml" }]), "Read Cargo.toml");
  assert.equal(subagentActivity([{ ...child("c", "s"), name: "Read", summary: "" }]), "Read");
});

test("generic launch titles are skipped while looking for the task", () => {
  const generic = { ...launch("s", "Running", { label: "", task: "agent" }), summary: "Count files" };
  assert.equal(subagentHeading(generic, []).detail, "Count files");
});

test("the card's styles win over the collapsible rules after them", () => {
  const css = readFileSync(new URL("../web/styles.css", import.meta.url), "utf8");
  for (const selector of [
    ".collapsible.subagent-card",
    ".collapsible.subagent-card > summary",
    ".collapsible-body.subagent-body",
  ]) {
    assert.ok(css.includes(`\n${selector} {`), selector);
  }
});
