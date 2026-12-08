import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { MAX_SPEAK_CHARS, prepareSpeakableText, splitForSpeech } from "../web/speakable.js";

// Same cases as the desktop `prepare_speakable_text` tests in creso-speech.
const cases = JSON.parse(
  readFileSync(new URL("../../creso-speech/src/speakable/cases.json", import.meta.url), "utf8"),
);

test("matches every shared desktop case", () => {
  assert.ok(cases.length > 40);
  for (const [input, expected] of cases) {
    assert.equal(prepareSpeakableText(input), expected, `input: ${JSON.stringify(input)}`);
  }
});

test("missing text speaks nothing", () => {
  assert.equal(prepareSpeakableText(undefined), "");
  assert.equal(prepareSpeakableText(null), "");
});

test("long text is capped at a sentence end", () => {
  const spoken = prepareSpeakableText("This is one sentence. ".repeat(1_000));
  assert.ok(spoken.length <= MAX_SPEAK_CHARS);
  assert.ok(spoken.endsWith("sentence."));
});

test("long text without sentence ends is capped on a code point boundary", () => {
  const spoken = prepareSpeakableText("Grüße äöü 𝒜𝒷𝒸 ".repeat(1_000).replaceAll(".", ""));
  assert.ok(spoken.length <= MAX_SPEAK_CHARS + 1);
  assert.ok(spoken.endsWith("."));
  assert.ok(spoken.isWellFormed());
});

test("speech chunks stay short and keep every word in order", () => {
  const text = prepareSpeakableText("Short one. ".repeat(40) + "word ".repeat(120));
  const chunks = splitForSpeech(text, 100);
  assert.ok(chunks.length > 2);
  assert.ok(chunks.every((chunk) => chunk.length > 0 && chunk.length <= 100));
  assert.equal(chunks.join(" "), text);
});

test("short text stays one chunk and empty text has none", () => {
  assert.deepEqual(splitForSpeech("Hello there. How are you?"), ["Hello there. How are you?"]);
  assert.deepEqual(splitForSpeech(""), []);
});
