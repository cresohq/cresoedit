import assert from "node:assert/strict";
import test from "node:test";
import { renderMarkdown } from "../web/markdown.js";

globalThis.document = {
  createElement(tag) {
    return {
      tag,
      children: [],
      appendChild(child) {
        this.children.push(child);
      },
      setAttribute(name, value) {
        this[name] = value;
      },
      addEventListener() {},
    };
  },
  createTextNode(text) {
    return text;
  },
};

function renderLine(markdown) {
  const [paragraph] = renderMarkdown(markdown).children;
  assert.equal(paragraph.tag, "p");
  return paragraph.children;
}

const fileUri = "file:///Users/dev/cresoedit/crates/creso-projects/src/symbols/resolve.rs#L129-L198";

test("bare local references keep surrounding punctuation and show the line range", () => {
  const [before, reference, after] = renderLine(`See (${fileUri}).`);
  assert.equal(before, "See (");
  assert.equal(reference.tag, "code");
  assert.equal(reference.textContent, "resolve.rs:129–198");
  assert.equal(reference.title, fileUri);
  assert.equal(after, ").");

  const [bareReference, punctuation] = renderLine(`${fileUri},`);
  assert.equal(bareReference.textContent, "resolve.rs:129–198");
  assert.equal(punctuation, ",");
});

test("Markdown file references keep labels and show line ranges with filename labels", () => {
  const [strong] = renderLine(`**[\`resolve.rs\`](${fileUri})**`);
  assert.equal(strong.tag, "strong");
  assert.equal(strong.children[0].textContent, "resolve.rs:129–198");

  const [reference] = renderLine(`[See the implementation](${fileUri})`);
  assert.equal(reference.textContent, "See the implementation");
  assert.equal(reference.title, fileUri);
});

test("local references support escaped filenames and angle-bracket destinations", () => {
  const [autolink] = renderLine("<file:///work/project%20notes.md#L7>");
  assert.equal(autolink.textContent, "project notes.md:7");
  const [labeled] = renderLine("[project notes.md](<file:///work/project notes.md#L7>)");
  assert.equal(labeled.textContent, "project notes.md:7");
  const [malformed] = renderLine("file:///work/%FF.md");
  assert.equal(malformed.textContent, "%FF.md");
});

test("web links and literal inline code retain their rendering", () => {
  const [link, , plainLink, , code] = renderLine(
    `[Docs](https://example.com/docs) http://example.com \`${fileUri}\``,
  );
  assert.equal(link.tag, "a");
  assert.equal(link.textContent, "Docs");
  assert.equal(link.href, "https://example.com/docs");
  assert.equal(link.rel, "noopener noreferrer");
  assert.equal(plainLink.tag, "a");
  assert.equal(plainLink.href, "http://example.com");
  assert.equal(code.tag, "code");
  assert.equal(code.textContent, fileUri);
  assert.equal(code.title, undefined);
});

test("numbered task lists render agent-controlled checked and unchecked states", () => {
  const [list] = renderMarkdown("3) Setup\n4) [X] **Implement**\n5) [ ] Verify").children;
  assert.equal(list.tag, "ol");
  assert.equal(list.start, 3);
  const [setup, completed, pending] = list.children;
  assert.deepEqual(setup.children, ["Setup"]);
  const [checked, completedText] = completed.children;
  assert.equal(checked.type, "checkbox");
  assert.equal(checked.disabled, true);
  assert.equal(checked.checked, true);
  assert.equal(completedText.children[0].tag, "strong");
  const [unchecked, pendingText] = pending.children;
  assert.equal(unchecked.disabled, true);
  assert.equal(unchecked.checked, false);
  assert.deepEqual(pendingText.children, ["Verify"]);
});

test("nested tasks and their continuation lines stay under their parent item", () => {
  const [list, after] = renderMarkdown(
    "- [x] Parent\n\n  - [ ] Child\n    More detail\n- [ ] Next sibling\n\nAfter",
  ).children;
  const [parent, sibling] = list.children;
  const [, parentText, nested] = parent.children;
  assert.deepEqual(parentText.children, ["Parent"]);
  assert.equal(nested.tag, "ul");
  const [checkbox, childText] = nested.children[0].children;
  assert.equal(checkbox.checked, false);
  assert.equal(childText.children[0], "Child");
  assert.equal(childText.children[1].tag, "br");
  assert.equal(childText.children[2], "More detail");
  assert.deepEqual(sibling.children[1].children, ["Next sibling"]);
  assert.deepEqual(after.children, ["After"]);
});

test("incomplete Markdown and fenced code with an info string keep rendering", () => {
  const [headingDraft] = renderMarkdown("# ").children;
  assert.deepEqual(headingDraft.children, ["# "]);

  const [streamed] = renderMarkdown("```rust title=main.rs\nfn main()").children;
  assert.equal(streamed.children[0].children[0].textContent, "rust");
  assert.equal(streamed.children[1].children[0].textContent, "fn main()");

  const [block, list] = renderMarkdown("````md\n```\n- [x] Literal\n````\n- [ ] Task").children;
  assert.equal(block.children[1].children[0].textContent, "```\n- [x] Literal");
  assert.equal(list.children[0].children[0].checked, false);
});

test("fenced code inside list items is a code block without the item's indent", () => {
  const [list, ...rest] = renderMarkdown(
    "1. Run:\n   ```sh\n   if a\n     b\n\n   ```\n   Then wait\n   a bit.\n\n2. Next:\n\n    ~~~\n    c\n    ~~~\n\n   Done",
  ).children;
  assert.deepEqual(rest, []);
  const [first, second] = list.children;
  const [text, block, after] = first.children;
  assert.equal(text, "Run:");
  assert.equal(block.className, "md-code-block");
  assert.equal(block.children[0].children[0].textContent, "sh");
  assert.equal(block.children[1].children[0].textContent, "if a\n  b\n");
  assert.equal(after.tag, "p");
  assert.deepEqual([after.children[0], after.children[1].tag, after.children[2]], ["Then wait", "br", "a bit."]);
  assert.equal(second.children[1].children[1].children[0].textContent, "c");
  assert.deepEqual(second.children[2].children, ["Done"]);
});

test("code can start on the marker line, in a nested item, and while it streams in", () => {
  const [list] = renderMarkdown(
    "- ```sh\n  a\n  ```\n- [ ] Task\n  - Child\n    ```\n    - b\n    ```\n- Last\n  ```sh\n  streamed",
  ).children;
  const [code, task, last] = list.children;
  assert.equal(code.children[0].children[1].children[0].textContent, "a");
  const child = task.children[2].children[0];
  assert.equal(child.children[1].children[1].children[0].textContent, "- b");
  assert.equal(last.children[1].children[1].children[0].textContent, "streamed");
});
