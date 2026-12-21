import assert from "node:assert/strict";
import { test } from "node:test";

import {
  REFILL_WINDOW_MS,
  REPEAT_WINDOW_MS,
  isLikelyRepeat,
  isRefillOfSent,
  isSameMessage,
  isUnanswered,
  newRequestId,
  sendWithRetry,
} from "../web/send_guard.js";

const dictated =
  "Ich glaube wir müssen mal allgemein ein richtiges werbevideo machen, wo man quasi von remote " +
  "steuern kann und ist dann noch auf einem Plattform verfügbar und äh weißt du wie ich meine";
// What iOS dictation wrote back after Send: the same message without the filler word.
const rewritten = dictated.replace("und äh weißt", "und weißt");

test("a dictation rewrite of the sent message counts as the same message", () => {
  const sent = { text: dictated, at: 1_000 };
  assert.equal(isSameMessage(sent, rewritten), true);
  assert.equal(isLikelyRepeat(sent, rewritten, 1_000 + REPEAT_WINDOW_MS), true);
  assert.equal(isLikelyRepeat(sent, rewritten, 1_001 + REPEAT_WINDOW_MS), false);
  assert.equal(isRefillOfSent(sent, rewritten, 1_000 + REFILL_WINDOW_MS), true);
  assert.equal(isRefillOfSent(sent, rewritten, 1_001 + REFILL_WINDOW_MS), false);
});

test("different or short messages are never held back", () => {
  const sent = { text: dictated, at: 0 };
  assert.equal(isLikelyRepeat(sent, "Und jetzt bitte noch die Tests für den Server schreiben", 10), false);
  assert.equal(isLikelyRepeat({ text: "weiter", at: 0 }, "weiter", 10), false);
  assert.equal(isLikelyRepeat(null, dictated, 10), false);
  assert.equal(isRefillOfSent(undefined, dictated, 10), false);
});

test("only requests without an answer count as unanswered", () => {
  assert.equal(isUnanswered(new TypeError("Load failed")), true);
  assert.equal(isUnanswered(Object.assign(new Error("x"), { status: 503 })), true);
  assert.equal(isUnanswered(Object.assign(new Error("x"), { status: 504 })), true);
  assert.equal(isUnanswered(Object.assign(new Error("x"), { status: 409 })), false);
  assert.equal(isUnanswered(Object.assign(new Error("x"), { status: 400 })), false);
});

test("request IDs are random hex without randomUUID", () => {
  const id = newRequestId({
    getRandomValues: (bytes) => bytes.fill(171),
  });
  assert.equal(id, "ab".repeat(16));
  assert.equal(newRequestId({ randomUUID: () => "uuid" }), "uuid");
});

test("an unanswered send is retried, an answered failure is not", async () => {
  const waits = [];
  const wait = async (ms) => waits.push(ms);
  let calls = 0;
  const flaky = async () => {
    calls += 1;
    if (calls < 3) throw new TypeError("Load failed");
    return "ok";
  };
  assert.equal(await sendWithRetry(flaky, [1, 2], wait), "ok");
  assert.equal(calls, 3);
  assert.deepEqual(waits, [1, 2]);

  let rejected = 0;
  const refuse = async () => {
    rejected += 1;
    throw Object.assign(new Error("offline"), { status: 409 });
  };
  await assert.rejects(sendWithRetry(refuse, [1, 2], wait), /offline/);
  assert.equal(rejected, 1);

  let lost = 0;
  const gone = async () => {
    lost += 1;
    throw new TypeError("Load failed");
  };
  await assert.rejects(sendWithRetry(gone, [1], wait), /Load failed/);
  assert.equal(lost, 2);
});
