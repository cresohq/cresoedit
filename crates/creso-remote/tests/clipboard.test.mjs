import assert from "node:assert/strict";
import { test } from "node:test";

import { copyText, legacyCopy } from "../web/clipboard.js";

function fakeDocument({ copies = true, throws = false } = {}) {
  const doc = {
    copied: [],
    attached: [],
    body: {
      appendChild(child) {
        doc.attached.push(child);
      },
    },
    createElement(tag) {
      const area = {
        tag,
        value: "",
        style: {},
        attributes: {},
        selection: null,
        setAttribute(name, value) {
          this.attributes[name] = value;
        },
        focus() {},
        select() {},
        setSelectionRange(start, end) {
          this.selection = [start, end];
        },
        remove() {
          doc.attached = doc.attached.filter((child) => child !== area);
        },
      };
      return area;
    },
    execCommand(command) {
      if (throws) throw new Error("denied");
      const area = doc.attached.at(-1);
      if (command !== "copy" || !copies || !area) return false;
      doc.copied.push(area.value.slice(...area.selection));
      return true;
    },
  };
  return doc;
}

function fakeClipboard({ rejects = false } = {}) {
  return {
    written: [],
    async writeText(text) {
      if (rejects) throw new Error("NotAllowedError");
      this.written.push(text);
    },
  };
}

const code = "fn main() {\n    println!(\"hi\");\n}\n";

test("a secure context copies through the async Clipboard API", async () => {
  const clipboard = fakeClipboard();
  const document = fakeDocument();
  const env = { isSecureContext: true, navigator: { clipboard }, document };
  assert.equal(await copyText(code, env), true);
  assert.deepEqual(clipboard.written, [code]);
  assert.deepEqual(document.copied, []);
});

test("plain HTTP falls back to a hidden textarea synchronously, within the tap", () => {
  const document = fakeDocument();
  const env = { isSecureContext: false, navigator: {}, document };
  const result = copyText(code, env);
  // Copied before the promise is awaited: the user gesture is still active.
  assert.deepEqual(document.copied, [code]);
  assert.deepEqual(document.attached, [], "the textarea is removed again");
  return result.then((ok) => assert.equal(ok, true));
});

test("the fallback textarea is read-only and selects the whole text for iOS", () => {
  const document = fakeDocument();
  let area;
  const createElement = document.createElement.bind(document);
  document.createElement = (tag) => (area = createElement(tag));
  assert.equal(legacyCopy(code, document), true);
  assert.equal(area.tag, "textarea");
  assert.equal(area.attributes.readonly, "");
  assert.deepEqual(area.selection, [0, code.length]);
  assert.equal(area.style.position, "fixed");
});

test("a rejected Clipboard API write still tries the fallback", async () => {
  const document = fakeDocument();
  const env = { isSecureContext: true, navigator: { clipboard: fakeClipboard({ rejects: true }) }, document };
  assert.equal(await copyText(code, env), true);
  assert.deepEqual(document.copied, [code]);
});

test("copying reports failure when neither path works", async () => {
  for (const document of [fakeDocument({ copies: false }), fakeDocument({ throws: true }), undefined]) {
    const env = { isSecureContext: false, navigator: {}, document };
    assert.equal(await copyText(code, env), false);
    if (document) assert.deepEqual(document.attached, []);
  }
});
