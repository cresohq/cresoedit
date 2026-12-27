/**
 * Safe DOM-based Markdown renderer for CresoEdit Remote (chats & full plan viewer).
 * Never uses innerHTML with untrusted content; builds real DOM nodes to prevent XSS.
 */

import { copyText } from "./clipboard.js";

const FENCE_START = /^ {0,3}(`{3,}|~{3,})(.*)$/;
const HEADING = /^(#{1,4})\s+(.+)$/;
const THEMATIC_BREAK = /^\s*(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$/;
const LIST_ITEM = /^([ \t]*)(?:[-*+]|(\d{1,9})[.)])[ \t]+(.*)$/;

export function renderMarkdown(markdownText) {
  const root = document.createElement("div");
  root.className = "md-body";
  const text = (markdownText || "").replace(/\r\n/g, "\n");
  if (!text.trim()) {
    return root;
  }

  const lines = text.split("\n");
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    const fenceMatch = line.match(FENCE_START);
    if (fenceMatch) {
      i = appendCode(root, lines, i, fenceMatch, indentation(line));
      continue;
    }

    // Blank line
    if (!line.trim()) {
      i += 1;
      continue;
    }

    // Horizontal rule
    if (THEMATIC_BREAK.test(line)) {
      root.appendChild(document.createElement("hr"));
      i += 1;
      continue;
    }

    // Heading (# through ####)
    const headingMatch = line.match(HEADING);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const h = document.createElement(`h${level}`);
      appendInline(h, headingMatch[2]);
      root.appendChild(h);
      i += 1;
      continue;
    }

    // Markdown table
    if (
      line.includes("|") &&
      i + 1 < lines.length &&
      /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$/.test(lines[i + 1])
    ) {
      const tableLines = [line];
      i += 2; // skip separator row
      while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
        tableLines.push(lines[i]);
        i += 1;
      }
      root.appendChild(buildTable(tableLines));
      continue;
    }

    // Blockquote
    if (line.startsWith(">")) {
      const quoteLines = [];
      while (i < lines.length && lines[i].startsWith(">")) {
        quoteLines.push(lines[i].replace(/^>\s?/, ""));
        i += 1;
      }
      const bq = document.createElement("blockquote");
      quoteLines.forEach((qLine, idx) => {
        if (idx > 0) bq.appendChild(document.createElement("br"));
        appendInline(bq, qLine);
      });
      root.appendChild(bq);
      continue;
    }

    const listItem = readListItem(line);
    if (listItem) {
      i = appendList(root, lines, i, listItem);
      continue;
    }

    // Paragraph
    const paraLines = [line];
    i += 1;
    while (
      i < lines.length &&
      lines[i].trim() &&
      !FENCE_START.test(lines[i]) &&
      !HEADING.test(lines[i]) &&
      !THEMATIC_BREAK.test(lines[i]) &&
      !lines[i].startsWith(">") &&
      !LIST_ITEM.test(lines[i])
    ) {
      paraLines.push(lines[i]);
      i += 1;
    }
    const p = document.createElement("p");
    paraLines.forEach((pLine, idx) => {
      if (idx > 0) p.appendChild(document.createElement("br"));
      appendInline(p, pLine);
    });
    root.appendChild(p);
  }

  return root;
}

function indentation(line) {
  return line.match(/^[ \t]*/)[0].replaceAll("\t", "    ").length;
}

/** Drops the blank start of a line, but at most `columns` of it. */
function withoutIndent(line, columns) {
  let width = 0;
  let end = 0;
  while (width < columns && (line[end] === " " || line[end] === "\t")) {
    width += line[end] === "\t" ? 4 : 1;
    end += 1;
  }
  return line.slice(end);
}

/** Appends the code up to its closing fence, without the indent of its opening one. */
function appendCode(parent, lines, index, [, marker, info], indent) {
  const lang = info.trim().split(/\s+/, 1)[0] || "code";
  const fenceEnd = new RegExp(`^ {0,3}${marker[0]}{${marker.length},}[ \\t]*$`);
  const codeLines = [];
  index += 1;
  while (index < lines.length) {
    const line = withoutIndent(lines[index], indent);
    index += 1;
    if (fenceEnd.test(line)) break;
    codeLines.push(line);
  }
  parent.appendChild(buildCodeBlock(lang, codeLines.join("\n")));
  return index;
}

function readListItem(line = "") {
  const match = line.match(LIST_ITEM);
  if (!match || THEMATIC_BREAK.test(line)) return null;
  const [, leadingSpace, number, text] = match;
  const indent = indentation(leadingSpace);
  const textIndent = indent + line.length - leadingSpace.length - text.length;
  return { indent, textIndent, number, text };
}

function appendList(parent, lines, index, firstItem) {
  const { indent, number } = firstItem;
  const ordered = number !== undefined;
  const list = document.createElement(ordered ? "ol" : "ul");
  if (ordered) list.start = Number(number);
  parent.appendChild(list);

  let marker = firstItem;
  while (marker?.indent === indent && (marker.number !== undefined) === ordered) {
    const item = document.createElement("li");
    list.appendChild(item);
    // Where the next line of text goes; `null` after a block, which ends the text before it.
    let content = null;
    const fence = marker.text.match(FENCE_START);
    if (fence) {
      index = appendCode(item, lines, index, fence, marker.textIndent);
    } else {
      content = appendListItemContent(item, marker.text);
      index += 1;
    }

    while (index < lines.length) {
      const next = skipListGap(lines, index, indent);
      if (next !== index) content = null;
      index = next;
      const line = lines[index];
      if (!line.trim() || indentation(line) <= indent || THEMATIC_BREAK.test(line)) break;
      const nested = readListItem(line);
      const nestedFence = line.trimStart().match(FENCE_START);
      if (nested) {
        index = appendList(item, lines, index, nested);
        content = null;
      } else if (nestedFence) {
        index = appendCode(item, lines, index, nestedFence, indentation(line));
        content = null;
      } else {
        if (content) {
          content.appendChild(document.createElement("br"));
        } else {
          content = document.createElement("p");
          item.appendChild(content);
        }
        appendInline(content, line.trim());
        index += 1;
      }
    }

    marker = readListItem(lines[index]);
  }
  return index;
}

/** Skips blank lines when the item or its list goes on behind them. */
function skipListGap(lines, index, indent) {
  let next = index;
  while (lines[next]?.trim() === "") next += 1;
  if (next === lines.length) return index;
  return indentation(lines[next]) > indent || readListItem(lines[next])?.indent === indent ? next : index;
}

function appendListItemContent(item, text) {
  const task = text.match(/^\[([ xX])\](?:[ \t]+(.*)|$)/);
  if (!task) {
    appendInline(item, text);
    return item;
  }

  item.className = "md-task-item";
  const checkbox = document.createElement("input");
  checkbox.type = "checkbox";
  checkbox.className = "md-task-checkbox";
  checkbox.checked = task[1].toLowerCase() === "x";
  checkbox.disabled = true;
  checkbox.setAttribute("aria-label", "Task status");
  item.appendChild(checkbox);

  const content = document.createElement("span");
  appendInline(content, task[2] || "");
  item.appendChild(content);
  return content;
}

function splitTableRow(row) {
  return row
    .trim()
    .replace(/^\|/, "")
    .replace(/\|$/, "")
    .split("|")
    .map((cell) => cell.trim());
}

function buildTable(tableLines) {
  const wrap = document.createElement("div");
  wrap.className = "md-table-wrap";
  const table = document.createElement("table");
  table.className = "md-table";

  const headers = splitTableRow(tableLines[0]);
  const thead = document.createElement("thead");
  const headRow = document.createElement("tr");
  for (const h of headers) {
    const th = document.createElement("th");
    appendInline(th, h);
    headRow.appendChild(th);
  }
  thead.appendChild(headRow);
  table.appendChild(thead);

  if (tableLines.length > 1) {
    const tbody = document.createElement("tbody");
    for (let r = 1; r < tableLines.length; r += 1) {
      const cells = splitTableRow(tableLines[r]);
      const tr = document.createElement("tr");
      for (let c = 0; c < headers.length; c += 1) {
        const td = document.createElement("td");
        appendInline(td, cells[c] || "");
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    }
    table.appendChild(tbody);
  }

  wrap.appendChild(table);
  return wrap;
}

function buildCodeBlock(lang, code) {
  const wrap = document.createElement("div");
  wrap.className = "md-code-block";

  const header = document.createElement("div");
  header.className = "md-code-header";

  const label = document.createElement("span");
  label.textContent = lang;
  header.appendChild(label);

  const copyBtn = document.createElement("button");
  copyBtn.type = "button";
  copyBtn.textContent = "Copy";
  copyBtn.addEventListener("click", async () => {
    // No `await` before `copyText`: its fallback needs the tap's user gesture.
    if (await copyText(code)) {
      copyBtn.textContent = "Copied";
      setTimeout(() => {
        copyBtn.textContent = "Copy";
      }, 1400);
    } else {
      copyBtn.textContent = "Failed";
    }
  });
  header.appendChild(copyBtn);

  const pre = document.createElement("pre");
  const codeEl = document.createElement("code");
  codeEl.textContent = code;
  pre.appendChild(codeEl);

  wrap.appendChild(header);
  wrap.appendChild(pre);
  return wrap;
}

function appendInline(parent, text) {
  const pattern =
    /`[^`\n]+`|\*\*[^*\n]+\*\*|\*[^*\n]+\*|\[(?<label>[^\]]+)\]\((?:(?<webUrl>https?:\/\/[^)\s]+)|(?<fileUrl>file:\/[^)\s]+)|<(?<wrappedFileUrl>file:\/[^<>]+)>)\)|<(?<fileAutolink>file:\/[^\s<>]+)>|(?<bareFile>file:\/[^\s<>()`]+)|https?:\/\/[^\s<>)]+/g;
  let lastIndex = 0;
  let match;

  while ((match = pattern.exec(text)) !== null) {
    if (match.index > lastIndex) {
      parent.appendChild(document.createTextNode(text.slice(lastIndex, match.index)));
    }
    const token = match[0];
    const { label, webUrl, fileUrl, wrappedFileUrl, fileAutolink, bareFile } = match.groups;
    const fileUri = fileUrl || wrappedFileUrl || fileAutolink || bareFile?.replace(/[.,;:!?]+$/, "");
    if (token.startsWith("`")) {
      const code = document.createElement("code");
      code.textContent = token.slice(1, -1);
      parent.appendChild(code);
    } else if (token.startsWith("**")) {
      const strong = document.createElement("strong");
      appendInline(strong, token.slice(2, -2));
      parent.appendChild(strong);
    } else if (token.startsWith("*")) {
      const em = document.createElement("em");
      appendInline(em, token.slice(1, -1));
      parent.appendChild(em);
    } else if (fileUri) {
      parent.appendChild(buildFileReference(fileUri, label));
      if (bareFile && fileUri.length < bareFile.length) {
        parent.appendChild(document.createTextNode(bareFile.slice(fileUri.length)));
      }
    } else {
      const a = document.createElement("a");
      a.textContent = label || token;
      a.href = webUrl || token;
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      parent.appendChild(a);
    }
    lastIndex = pattern.lastIndex;
  }

  if (lastIndex < text.length) {
    parent.appendChild(document.createTextNode(text.slice(lastIndex)));
  }
}

function buildFileReference(uri, label) {
  const [path, fragment] = uri.split("#", 2);
  const basename = path.split("?", 1)[0].split("/").pop() || path;
  let filename = basename;
  try {
    filename = decodeURIComponent(basename);
  } catch {
    // Keep the original name if the percent escapes are malformed.
  }

  const lineRange = fragment?.match(/^L?(\d+)(?:-L?(\d+))?$/i);
  let location = "";
  if (lineRange) {
    const [, firstLine, lastLine] = lineRange;
    location = lastLine ? `:${firstLine}–${lastLine}` : `:${firstLine}`;
  }
  const caption = label?.replace(/^`([^`]+)`$/, "$1");
  const code = document.createElement("code");
  code.className = "md-file-reference";
  code.textContent = caption && caption !== filename ? caption : filename + location;
  code.title = uri;
  return code;
}
