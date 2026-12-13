import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";

// A fake browser voice: records what is queued and lets the test end utterances.
const synth = {
  queue: [],
  cancelled: 0,
  get speaking() {
    return this.queue.length > 0;
  },
  pending: false,
  paused: false,
  speak(utterance) {
    this.queue.push(utterance);
  },
  cancel() {
    this.cancelled += 1;
    const dropped = this.queue;
    this.queue = [];
    // Browsers report cancelled utterances as interrupted.
    for (const utterance of dropped) utterance.onerror?.({ error: "interrupted" });
  },
  resume() {
    this.paused = false;
  },
};
globalThis.speechSynthesis = synth;
globalThis.SpeechSynthesisUtterance = class {
  constructor(text) {
    this.text = text;
  }
};

const { speechLang } = await import("../web/speakable.js");
const { readAloudKey, readAloudSupported, setReadAloudListener, stopReadAloud, toggleReadAloud } =
  await import("../web/read_aloud.js");

let changes = [];
setReadAloudListener((key) => changes.push(key));

beforeEach(() => {
  stopReadAloud();
  synth.queue = [];
  synth.cancelled = 0;
  changes = [];
});

test("is supported when the browser has speech synthesis", () => {
  assert.equal(readAloudSupported(), true);
});

test("a tap speaks the plain text and a second tap stops it", () => {
  assert.equal(toggleReadAloud("a", "## Done\nI changed `src/main.rs` for you."), "started");
  assert.deepEqual(synth.queue.map((u) => u.text), ["Done. I changed main dot R S for you."]);
  assert.equal(readAloudKey(), "a");
  assert.deepEqual(changes, ["a"]);

  assert.equal(toggleReadAloud("a", "ignored"), "stopped");
  assert.equal(readAloudKey(), null);
  assert.equal(synth.queue.length, 0);
  assert.deepEqual(changes, ["a", null]);
});

test("a German reply reads the dot in file names in German", () => {
  toggleReadAloud("a", "Ich habe `src/main.rs` für dich geändert.");
  assert.deepEqual(synth.queue.map((u) => u.text), ["Ich habe main Punkt R S für dich geändert."]);
  // Words and voice match, whatever the phone's language is.
  assert.deepEqual(synth.queue.map((u) => u.lang), [speechLang("de", globalThis.navigator?.language)]);
});

test("starting another message stops the previous one", () => {
  toggleReadAloud("a", "First reply.");
  toggleReadAloud("b", "Second reply.");
  assert.equal(readAloudKey(), "b");
  assert.deepEqual(synth.queue.map((u) => u.text), ["Second reply."]);
  // The interrupted utterance of "a" does not clear the new session.
  assert.deepEqual(changes, ["a", null, "b"]);
});

test("playback ends after the last chunk finishes", () => {
  const long = "This sentence is long enough to need a few chunks. ".repeat(12);
  toggleReadAloud("a", long);
  assert.ok(synth.queue.length > 1);
  synth.queue[0].onend?.();
  assert.equal(readAloudKey(), "a");
  synth.queue.at(-1).onend();
  assert.equal(readAloudKey(), null);
  assert.deepEqual(changes, ["a", null]);
});

test("a speech error ends playback", () => {
  toggleReadAloud("a", "Hello there.");
  synth.queue[0].onerror({ error: "synthesis-failed" });
  assert.equal(readAloudKey(), null);
  assert.deepEqual(changes, ["a", null]);
});

test("a message with nothing speakable does not start", () => {
  assert.equal(toggleReadAloud("a", "```\nlet x = 1;\n```"), "empty");
  assert.equal(readAloudKey(), null);
  assert.equal(synth.queue.length, 0);
  assert.deepEqual(changes, []);
});

test("stopping when idle does nothing", () => {
  stopReadAloud();
  assert.equal(synth.cancelled, 0);
  assert.deepEqual(changes, []);
});

test("a browser that refuses to speak leaves nothing playing", () => {
  const speak = synth.speak;
  synth.speak = () => {
    throw new Error("not allowed");
  };
  try {
    assert.equal(toggleReadAloud("a", "Hello there."), "failed");
  } finally {
    synth.speak = speak;
  }
  assert.equal(readAloudKey(), null);
  assert.deepEqual(changes, []);
  assert.equal(toggleReadAloud("a", "Hello there."), "started");
});
