import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { MAX_SPEAK_CHARS, prepareSpeakableText, replyLanguage, speechLang, splitForSpeech } from "../web/speakable.js";

// Same cases as the desktop `prepare_speakable_text` tests in creso-speech.
const cases = JSON.parse(
  readFileSync(new URL("../../creso-speech/src/speakable/cases.json", import.meta.url), "utf8"),
);

test("matches every shared desktop case in both languages", () => {
  assert.ok(cases.length > 80);
  for (const [input, english, german = english] of cases) {
    const label = `input: ${JSON.stringify(input)}`;
    assert.equal(prepareSpeakableText(input, "en"), english, `${label} (en)`);
    assert.equal(prepareSpeakableText(input, "de"), german, `${label} (de)`);
  }
});

test("file names use the reply's language for the dot", () => {
  assert.equal(
    prepareSpeakableText("I changed `Cargo.toml` and src/main.rs."),
    "I changed Cargo dot toml and main dot R S.",
  );
  assert.equal(
    prepareSpeakableText("Ich habe `Cargo.toml` und src/main.rs geändert."),
    "Ich habe Cargo Punkt toml und main Punkt R S geändert.",
  );
  assert.equal(
    prepareSpeakableText("Die README.md und package.json fehlen noch."),
    "Die Riedmi Punkt M D und package Punkt Dschejsen fehlen noch.",
  );
});

test("the reply language comes from its prose, not its code", () => {
  assert.equal(replyLanguage("I fixed the bug and the tests pass now."), "en");
  assert.equal(replyLanguage("Ich habe den Fehler behoben, die Tests laufen jetzt."), "de");
  assert.equal(replyLanguage("Grüße aus Köln."), "de");
  const germanWithEnglishCode = "Das ist erledigt.\n```js\nif (a and b) { return the; }\n```\nSiehe `for it is the end`.";
  assert.equal(replyLanguage(germanWithEnglishCode), "de");
  assert.equal(replyLanguage("Ich habe ``if (a and the) ` x`` geändert."), "de");
  assert.equal(replyLanguage("Done, see [Doku](https://x.de/die/und/das) here."), "en");
  assert.equal(replyLanguage("Done, check src/die/und/das.rs and www.und.de now."), "en");
  assert.equal(replyLanguage("Builds die on CI."), "en");
  assert.equal(replyLanguage("Erledigt: `Cargo.toml` angepasst.", "en-US"), "de");
});

test("an undecided reply follows the phone's language, then English", () => {
  assert.equal(replyLanguage("Cargo.toml", "de-DE"), "de");
  assert.equal(replyLanguage("Cargo.toml", "en-US"), "en");
  assert.equal(replyLanguage("Cargo.toml"), "en");
  assert.equal(replyLanguage(undefined, undefined), "en");
  assert.equal(replyLanguage("The file is ready.", "de-DE"), "en");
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

test("the voice speaks the language the text was prepared in", () => {
  assert.equal(speechLang("de", "de-AT"), "de-AT");
  assert.equal(speechLang("en", "en-GB"), "en-GB");
  assert.equal(speechLang("de", "en-US"), "de-DE");
  assert.equal(speechLang("en", "de-DE"), "en-US");
  assert.equal(speechLang("en"), "en-US");
});
