import assert from "node:assert/strict";
import { test } from "node:test";

import { LiveChat, applyPatch } from "../web/chat_live.js";

const chat = {
  summary: { title: "#1", run_state: "working" },
  messages: [
    { id: 1, text: "hi" },
    { id: 2, text: "Hel" },
  ],
  can_steer: true,
};

function follower(open = { workspaceId: "w", chatId: "c" }) {
  const sent = [];
  const live = new LiveChat((command) => sent.push(command));
  live.supported = true;
  live.follow("w", "c", chat, "base-1");
  return { live, sent, open };
}

test("a patch appends, replaces, adds, and removes without touching the old state", () => {
  const before = JSON.stringify(chat);
  const next = applyPatch(chat, {
    o: {
      summary: { o: { run_state: { v: "idle" } } },
      messages: { n: 3, l: [[1, { o: { text: { a: "lo 👋" } } }], [2, { v: { id: 3, text: "x" } }]] },
    },
    x: ["can_steer"],
  });
  assert.deepEqual(next, {
    summary: { title: "#1", run_state: "idle" },
    messages: [
      { id: 1, text: "hi" },
      { id: 2, text: "Hello 👋" },
      { id: 3, text: "x" },
    ],
  });
  assert.equal(JSON.stringify(chat), before);
  assert.equal(next.messages[0], chat.messages[0], "unchanged messages are shared");
});

test("a list can shrink", () => {
  assert.deepEqual(applyPatch([1, 2, 3], { n: 1, l: [] }), [1]);
});

test("a patch that does not fit throws", () => {
  assert.throws(() => applyPatch(null, { a: "x" }));
  assert.throws(() => applyPatch(null, { o: {} }));
  assert.throws(() => applyPatch([], { n: 2, l: [] }));
  assert.throws(() => applyPatch("x", {}));
});

test("following a chat names the loaded state and confirms each update", () => {
  const { live, sent, open } = follower();
  assert.deepEqual(sent, [
    { type: "watch_chat", watch: 1, workspace_id: "w", chat_id: "c", base: "base-1" },
  ]);
  const event = { watch: 1, seq: 1, patch: { o: { messages: { n: 2, l: [[1, { o: { text: { a: "lo" } } }]] } } } };
  assert.equal(live.receive(event, open).messages[1].text, "Hello");
  assert.deepEqual(sent.at(-1), { type: "confirm_chat", watch: 1, seq: 1 });
  const more = { watch: 1, seq: 2, patch: { o: { messages: { n: 2, l: [[1, { o: { text: { a: "!" } } }]] } } } };
  assert.equal(live.receive(more, open).messages[1].text, "Hello!");
});

test("updates of an earlier watch are ignored", () => {
  const { live, sent, open } = follower();
  live.follow("w", "c", chat, "base-2");
  const count = sent.length;
  assert.equal(live.receive({ watch: 1, seq: 1, patch: { v: {} } }, open), null);
  assert.equal(sent.length, count);
});

test("a closed or changed chat stops the updates", () => {
  for (const open of [null, { workspaceId: "w", chatId: "other" }]) {
    const { live, sent } = follower();
    assert.equal(live.receive({ watch: 1, seq: 1, patch: { v: {} } }, open), null);
    assert.deepEqual(sent.at(-1), { type: "unwatch_chat" });
  }
});

test("a patch that does not fit asks for the whole chat", () => {
  const { live, sent, open } = follower();
  assert.equal(live.receive({ watch: 1, seq: 1, patch: { a: "x" } }, open), null);
  assert.deepEqual(sent.at(-1), {
    type: "watch_chat",
    watch: 2,
    workspace_id: "w",
    chat_id: "c",
    base: null,
  });
  assert.equal(live.receive({ watch: 2, seq: 1, patch: { v: chat } }, open), chat);
});

test("older hosts are not asked for differences", () => {
  const sent = [];
  new LiveChat((command) => sent.push(command)).follow("w", "c", chat, "b");
  assert.deepEqual(sent, []);
});
